mod agent_session;
mod capture;
mod convert;
mod execution;
mod feedback;
mod handlers;
mod inspect;
mod jobs;
mod limits;
mod link;
mod models;
mod objectives;
mod projection;
mod recovery;
mod resources;
mod review;
mod startup;
mod state;
mod terminal;
#[cfg(test)]
mod test_harness;

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender};
use std::time::Duration;

use lade_core::DomainError;
use lade_core::domain::ids::{CandidateId, ObjectiveId, Uuid, VerificationId, WorkspaceId};
use lade_core::domain::review::IntegrationPlan;
use lade_protocol::client::{ErrorCode, Outcome, Rejection, ReplyData, RequestName, Settings};
use lade_protocol::types::Id;
use lade_protocol::worker::WorkerResources;
use rusqlite::Transaction;

use crate::adapters::artifacts::ArtifactStore;
use crate::adapters::git::{GitError, SquashOutcome};
use crate::adapters::profile::ImportReport;
use crate::adapters::sandbox::{
    STORAGE_CHECK_INTERVAL, SandboxCgroups, SandboxError, SandboxTools, sandbox_available,
};
use crate::storage::{self, OperationKey, OperationState, Store};
use crate::supervision::{SupervisorEvent, Terminal, WorkerLauncher};
use crate::transport::Inbound;

pub use limits::ResourceLimits;
pub use startup::{RunningService, ServiceConfig, StartError, start};

use crate::support::{new_uuid, now_ms};
use convert::{durability_failure, wire_id};
use link::Controller;
use state::{ObjState, Runtime, WsState};

#[derive(Clone, Debug)]
pub(crate) struct Paths {
    pub state: PathBuf,
    pub worktrees: PathBuf,
    pub sessions: PathBuf,
    pub verify: PathBuf,
    pub tmp: PathBuf,
    pub run: PathBuf,
    pub sockets: PathBuf,
}

pub(crate) enum Msg {
    Link(Inbound),
    Supervisor(SupervisorEvent),
    Job(Completed),
    Tick,
    Shutdown,
}

impl From<Inbound> for Msg {
    fn from(inbound: Inbound) -> Self {
        Self::Link(inbound)
    }
}

/// A finished background job together with everything the service needs to continue the
/// request or event that started it. The job closure captures that context and returns it, so
/// each continuation is paired with its result by construction.
pub(crate) enum Completed {
    Launch {
        oid: ObjectiveId,
        generation: u64,
        out: jobs::LaunchOut,
    },
    Capture {
        oid: ObjectiveId,
        purpose: capture::CapturePurpose,
        result: Result<jobs::CaptureOut, Rejection>,
    },
    Freeze {
        oid: ObjectiveId,
        ctx: ReqCtx,
        candidate_id: CandidateId,
        result: Result<jobs::FreezeOut, Rejection>,
    },
    Refresh {
        oid: ObjectiveId,
        ctx: ReqCtx,
        candidate_id: CandidateId,
        new_id: CandidateId,
        result: Result<jobs::RefreshOut, Rejection>,
    },
    Verify {
        oid: ObjectiveId,
        verification_id: VerificationId,
        out: jobs::VerifyOut,
    },
    Integrate {
        oid: ObjectiveId,
        ctx: ReqCtx,
        plan: IntegrationPlan,
        journal_id: Uuid,
        result: Result<SquashOutcome, GitError>,
    },
    Cleanup {
        oid: ObjectiveId,
        ctx: ReqCtx,
        confirm: bool,
        result: Result<(), Rejection>,
    },
    DeleteHistory {
        oid: ObjectiveId,
        ctx: ReqCtx,
        result: Result<(), Rejection>,
    },
    Complete {
        oid: ObjectiveId,
        ctx: ReqCtx,
        result: Result<bool, Rejection>,
    },
    Query {
        ctx: ReqCtx,
        result: Result<ReplyData, Rejection>,
    },
    Catalog {
        result: Result<models::CatalogData, String>,
    },
    ProfileImport {
        ctx: ReqCtx,
        result: Result<ImportReport, Rejection>,
    },
    Reload {
        oid: ObjectiveId,
        ctx: ReqCtx,
        result: Result<(WorkerResources, PathBuf), Rejection>,
    },
    TerminalOpen {
        oid: ObjectiveId,
        ctx: ReqCtx,
        terminal_id: Id,
        writable: bool,
        size: (u16, u16),
        result: Result<Terminal, Rejection>,
    },
    Storage {
        usage: Vec<execution::StorageUsage>,
    },
    Sandbox {
        result: Result<SandboxTools, SandboxError>,
    },
}

pub(crate) struct ReqCtx {
    pub conn: u64,
    pub request_id: Id,
    pub name: RequestName,
    pub op: Option<OpInfo>,
    pub recorded: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct OpInfo {
    pub id: Id,
    pub digest: String,
}

impl OpInfo {
    pub(crate) fn key(&self, name: RequestName) -> OperationKey<'_> {
        OperationKey {
            id: &self.id,
            digest: &self.digest,
            name,
        }
    }
}

pub(crate) enum Flow {
    Done,
    Deferred,
}

/// How often the ticker wakes the service thread to flush deltas and check timeouts.
pub(crate) const TICK: Duration = Duration::from_millis(100);
/// Ticks between storage-usage checks.
const STORAGE_CHECK_TICKS: u128 = STORAGE_CHECK_INTERVAL.as_millis() / TICK.as_millis();

/// The service's single-threaded state. The comments say who changes each group: the core
/// records are shared by every capability, while each remaining capability keeps its state in
/// one field owned by its module.
pub(crate) struct Service {
    // Infrastructure, set up by mod.rs and startup.rs; link.rs holds jobs while a request is
    // dispatched, and the service.stop handler sets `stopping`.
    store: Store,
    paths: Paths,
    artifacts: Arc<ArtifactStore>,
    large_blobs: Arc<jobs::LargeBlobs>,
    launcher: Arc<dyn WorkerLauncher>,
    supervisor_tx: SyncSender<SupervisorEvent>,
    queue_tx: SyncSender<Msg>,
    pools: jobs::Pools,
    held: Option<Vec<(bool, jobs::Task)>>,
    sandbox: SandboxProbe,
    cgroups: Option<Arc<SandboxCgroups>>,
    limits: ResourceLimits,
    test_fixture_provider: bool,
    ticks: u64,
    stopping: bool,
    // The client link and event stream (link.rs); recovery adds its notes for the next client.
    epoch: Id,
    sequence: u64,
    controller: Option<Controller>,
    recovery_notes: Vec<String>,
    // Core records, read and written by every capability module and loaded by recovery.
    // An Objective changes only after the commit that records it succeeds (`commit_obj`,
    // `commit_obj_with`); session configuration is the one documented exception. `runtime`
    // holds per-Objective state that is never stored: busy markers and worker control.
    workspaces: BTreeMap<WorkspaceId, WsState>,
    objectives: BTreeMap<ObjectiveId, ObjState>,
    runtime: HashMap<ObjectiveId, Runtime>,
    settings: Settings,
    // Activity sequencing and live items (execution/activity.rs) and accepted-input numbering
    // (feedback.rs), both seeded by recovery.
    activity_seq: HashMap<ObjectiveId, u64>,
    input_seq: u64,
    live: execution::LiveActivity,
    // One field per remaining capability, changed by the module named beside it.
    catalog: models::CatalogCache,                        // models.rs
    extension_approvals: HashMap<(String, String), bool>, // resources.rs
    agent_sessions: agent_session::AgentSessions,         // agent_session/
    terminals: terminal::Terminals,                       // terminal.rs
    integrations: review::Integrations, // review/integrate.rs; targets also by projection/
    storage: limits::StorageState,      // limits.rs (free space), execution/writable.rs (usage)
}

fn recordable(rejection: &Rejection) -> bool {
    rejection.code != ErrorCode::DurabilityFailure
}

impl Service {
    /// Builds a service over `pools`, loads its durable state, recovers from an unclean stop and
    /// probes the sandbox, so a service is never seen with its records still unloaded.
    ///
    /// # Errors
    ///
    /// The [`StartError`] of a store read or of restart recovery.
    #[expect(
        clippy::too_many_arguments,
        reason = "each argument is a separately built resource the service takes ownership of"
    )]
    fn new(
        config: &ServiceConfig,
        store: Store,
        paths: Paths,
        artifacts: Arc<ArtifactStore>,
        launcher: Arc<dyn WorkerLauncher>,
        supervisor_tx: SyncSender<SupervisorEvent>,
        queue_tx: SyncSender<Msg>,
        pools: jobs::Pools,
    ) -> Result<Self, StartError> {
        let mut service = Self {
            store,
            paths,
            artifacts,
            large_blobs: Arc::default(),
            launcher,
            supervisor_tx,
            queue_tx,
            pools,
            epoch: wire_id(new_uuid()),
            sequence: 0,
            controller: None,
            workspaces: BTreeMap::new(),
            objectives: BTreeMap::new(),
            runtime: HashMap::new(),
            settings: Settings {
                verification_commands: Vec::new(),
                default_model: None,
            },
            activity_seq: HashMap::new(),
            input_seq: 0,
            live: execution::LiveActivity::default(),
            ticks: 0,
            sandbox: SandboxProbe::default(),
            catalog: models::CatalogCache::default(),
            extension_approvals: HashMap::new(),
            agent_sessions: agent_session::AgentSessions::default(),
            terminals: terminal::Terminals::default(),
            stopping: false,
            limits: config.limits.clone(),
            recovery_notes: Vec::new(),
            integrations: review::Integrations::default(),
            held: None,
            storage: limits::StorageState::new(config.storage_limit_bytes),
            cgroups: config.cgroups.clone(),
            test_fixture_provider: config.test_fixture_provider,
        };
        service.load()?;
        service.load_resources()?;
        service.load_agent_sessions()?;
        // Recovery reconciles the loaded Objectives and journal, so it runs last.
        service.recover()?;
        service.sandbox_probed(probe_sandbox());
        Ok(service)
    }

    fn run(mut self, queue: &Receiver<Msg>) {
        while let Ok(message) = queue.recv() {
            match message {
                Msg::Link(inbound) => self.on_link(inbound),
                Msg::Supervisor(event) => self.on_supervisor(event),
                Msg::Job(completed) => self.on_job(completed),
                Msg::Tick => self.on_tick(),
                Msg::Shutdown => break,
            }
            if self.stopping {
                eprintln!("laded: stopping on request of the controlling client");
                break;
            }
        }
        self.flush_activity();
        self.drop_terminals(None, true);
        for runtime in self.runtime.values_mut() {
            if let Some(mut control) = runtime.control.take() {
                control.terminate();
            }
        }
        if let Some(controller) = self.controller.take() {
            controller.out.close();
        }
        self.pools.shutdown();
    }

    pub(crate) fn commit(
        &mut self,
        ctx: Option<&mut ReqCtx>,
        outcome: Option<&ReplyData>,
        writes: impl FnOnce(&Transaction<'_>) -> rusqlite::Result<()>,
    ) -> Result<(), Rejection> {
        let now = now_ms();
        let tx = self
            .store
            .begin()
            .map_err(store_failed("begin", "store unavailable"))?;
        writes(&tx).map_err(store_failed("write", "state could not be recorded"))?;
        let mut journaled = false;
        if let (Some(ctx), Some(data)) = (ctx.as_deref(), outcome)
            && let Some(op) = &ctx.op
        {
            storage::record_operation(
                &tx,
                op.key(ctx.name),
                OperationState::Completed,
                Some(&Outcome::Ok(Box::new(data.clone()))),
                now,
            )
            .map_err(store_failed(
                "journal",
                "operation outcome could not be recorded",
            ))?;
            journaled = true;
        }
        tx.commit()
            .map_err(store_failed("commit", "state could not be recorded"))?;
        if journaled && let Some(ctx) = ctx {
            ctx.recorded = true;
        }
        Ok(())
    }

    /// Applies the policy for state changes that have no request to reject (worker events,
    /// job completions): a failed write is logged once with what was lost and its cause, and
    /// the caller sees `false` and decides whether to go on without it.
    pub(crate) fn persisted(what: &str, oid: ObjectiveId, result: Result<(), Rejection>) -> bool {
        match result {
            Ok(()) => true,
            Err(rejection) => {
                eprintln!(
                    "laded: could not record {what} objective={oid}: {}",
                    rejection.detail
                );
                false
            }
        }
    }

    /// Applies the policy for domain transitions that have no request to reject (worker events,
    /// job completions): a refused transition is logged with what was refused and why, and the
    /// caller gets `None` and leaves the Objective, its record and its notices unchanged.
    pub(crate) fn applied<T>(
        what: &str,
        oid: ObjectiveId,
        result: Result<T, DomainError>,
    ) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(error) => {
                eprintln!("laded: could not apply {what} objective={oid}: {error}");
                None
            }
        }
    }

    pub(crate) fn spawn(&mut self, work: impl FnOnce() -> Completed + Send + 'static) {
        self.spawn_in(false, work);
    }

    pub(crate) fn spawn_verify(&mut self, work: impl FnOnce() -> Completed + Send + 'static) {
        self.spawn_in(true, work);
    }

    fn spawn_in(&mut self, verify: bool, work: impl FnOnce() -> Completed + Send + 'static) {
        let tx = self.queue_tx.clone();
        let task: jobs::Task = Box::new(move || {
            let _ = tx.send(Msg::Job(work()));
        });
        if let Some(held) = self.held.as_mut() {
            held.push((verify, task));
            return;
        }
        self.pools.submit(verify, task);
    }

    pub(crate) fn reap(&self, work: impl FnOnce() + Send + 'static) {
        match &self.pools.reaper {
            Some(reaper) => reaper.submit(work),
            None => work(),
        }
    }

    fn on_tick(&mut self) {
        self.ticks += 1;
        self.flush_deltas();
        self.pump_terminals();
        if self.ticks.is_multiple_of(10) {
            self.flush_activity();
            self.check_free_space();
        }
        if u128::from(self.ticks).is_multiple_of(STORAGE_CHECK_TICKS) {
            self.check_storage();
            self.recheck_sandbox();
        }
        self.check_timeouts();
        self.expire_session_commands();
    }

    /// The sandbox tools when the last probe passed; never probes, so projection and requests
    /// never wait for bubblewrap on the service thread.
    pub(crate) fn sandbox_tools(&self) -> Option<SandboxTools> {
        self.sandbox.tools.clone()
    }

    /// Probes again off the service thread while the sandbox is unavailable.
    fn recheck_sandbox(&mut self) {
        if self.sandbox.tools.is_some() || self.sandbox.probing {
            return;
        }
        self.sandbox.probing = true;
        self.spawn(|| Completed::Sandbox {
            result: probe_sandbox(),
        });
    }

    /// Records a probe: success is kept for the life of the service, and each new failure cause
    /// is logged once. When the sandbox becomes available, every Objective is projected again so
    /// clients see checks and terminals enabled.
    pub(crate) fn sandbox_probed(&mut self, result: Result<SandboxTools, SandboxError>) {
        self.sandbox.probing = false;
        match result {
            Ok(tools) => {
                self.sandbox.tools = Some(tools);
                if self.sandbox.failure.take().is_some() {
                    eprintln!("laded: sandbox check passed; checks and terminals are available");
                    let ids: Vec<ObjectiveId> = self.objectives.keys().copied().collect();
                    for oid in ids {
                        self.emit_objective(oid);
                    }
                }
            }
            Err(error) => {
                let cause = error.to_string();
                if self.sandbox.failure.as_deref() != Some(cause.as_str()) {
                    eprintln!(
                        "laded: sandbox check failed, checks and terminals are unavailable \
                         (retried every {}s): {cause}",
                        STORAGE_CHECK_INTERVAL.as_secs()
                    );
                }
                self.sandbox.failure = Some(cause);
            }
        }
    }
}

/// The bubblewrap sandbox that checks and terminals run in, as last probed. Success is kept;
/// a failure is retried on the storage-check tick, the way the agent launcher's preflight
/// re-probes until it passes, so installing bubblewrap needs no restart.
#[derive(Default)]
struct SandboxProbe {
    tools: Option<SandboxTools>,
    probing: bool,
    failure: Option<String>,
}

fn probe_sandbox() -> Result<SandboxTools, SandboxError> {
    let tools = SandboxTools::locate()?;
    sandbox_available(&tools)?;
    Ok(tools)
}

/// Logs a store failure at `stage` with its cause and rejects with `detail`: the policy for every
/// SQLite error a request meets.
pub(crate) fn store_failed(
    stage: &'static str,
    detail: &'static str,
) -> impl Fn(rusqlite::Error) -> Rejection {
    move |e| {
        eprintln!("laded: store {stage} failed: {}", sql_cause(&e));
        durability_failure(detail)
    }
}

/// The cause of a store failure for the log: SQLite's primary and extended result codes, which
/// tell a full disk, a busy or locked database and corruption apart, or the kind of mapping error.
fn sql_cause(error: &rusqlite::Error) -> String {
    match error {
        rusqlite::Error::SqliteFailure(e, _) => {
            format!("sqlite {:?} (extended code {})", e.code, e.extended_code)
        }
        rusqlite::Error::InvalidColumnType(..) => "invalid_column".into(),
        _ => "sql_error".into(),
    }
}
