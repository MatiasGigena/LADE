//! Display wording for view-model values: labels for states and badges, times and sizes, and the
//! Objective journey.

use std::fmt::Write as _;

use crate::presentation::state::model::{
    ActivityRole, ApprovalState, Attention, Basis, CandidateId, CandidateStatus, ChangeStatus,
    DeliveryMode, DeliveryState, ExecutionState, Lifecycle, ObjectiveDetail, Reference,
    ReferenceVersion, SearchScope, SessionInfo, Side, TargetRef, Timestamp, VerificationState,
};

pub fn attention_label(attention: Attention) -> &'static str {
    match attention {
        Attention::NeedsAttention => "Needs attention",
        Attention::ReadyForReview => "Ready for review",
        Attention::Working => "Working",
        Attention::Idle => "Idle",
        Attention::Archived => "Archived",
    }
}

pub fn attention_sign(attention: Attention) -> &'static str {
    match attention {
        Attention::NeedsAttention => "!",
        Attention::ReadyForReview => "◎",
        Attention::Working => "↻",
        Attention::Idle => "○",
        Attention::Archived => "–",
    }
}

pub fn status_pill(lifecycle: Lifecycle, attention: Attention) -> (&'static str, &'static str) {
    match lifecycle {
        Lifecycle::Integrated => ("✓", "Integrated"),
        Lifecycle::CompletedNoChanges => ("✓", "Completed, no changes"),
        Lifecycle::Discarded => ("✕", "Discarded"),
        _ => (attention_sign(attention), attention_label(attention)),
    }
}

pub fn relative_time(now: Timestamp, then: Timestamp) -> String {
    let seconds = (now.0 - then.0).max(0) / 1000;
    match seconds {
        0..=44 => "just now".to_owned(),
        45..=119 => "1 min ago".to_owned(),
        120..=3_599 => format!("{} min ago", seconds / 60),
        3_600..=86_399 => {
            let hours = seconds / 3_600;
            if hours == 1 {
                "1 hour ago".to_owned()
            } else {
                format!("{hours} hours ago")
            }
        }
        _ => {
            let days = seconds / 86_400;
            if days == 1 {
                "1 day ago".to_owned()
            } else {
                format!("{days} days ago")
            }
        }
    }
}

pub fn duration_label(start: Timestamp, end: Timestamp) -> String {
    let ms = (end.0 - start.0).max(0);
    if ms < 1_000 {
        format!("{ms} ms")
    } else if ms < 60_000 {
        format!("{}.{} s", ms / 1_000, ms % 1_000 / 100)
    } else {
        format!("{} min {} s", ms / 60_000, (ms % 60_000) / 1_000)
    }
}

#[expect(
    clippy::cast_precision_loss,
    reason = "shown to one decimal; sizes beyond 2^52 bytes need not be exact"
)]
pub fn byte_size(bytes: u64) -> String {
    const UNITS: [&str; 3] = ["KiB", "MiB", "GiB"];
    if bytes < 1024 {
        return format!("{bytes} bytes");
    }
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    // From 1023.95 on, one decimal would round up to 1024.0.
    while value >= 1023.95 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

pub fn file_status(status: ChangeStatus) -> (&'static str, &'static str) {
    match status {
        ChangeStatus::Added => ("A", "Added"),
        ChangeStatus::Modified => ("M", "Modified"),
        ChangeStatus::Deleted => ("D", "Deleted"),
        ChangeStatus::Renamed => ("R", "Renamed"),
        ChangeStatus::TypeChanged => ("T", "Type changed"),
    }
}

pub fn verification_result(state: VerificationState) -> (&'static str, &'static str) {
    match state {
        VerificationState::Running => ("…", "Running"),
        VerificationState::Passed => ("✓", "Passed"),
        VerificationState::Failed => ("✕", "Failed"),
        VerificationState::Interrupted => ("!", "Interrupted"),
        VerificationState::Error => ("!", "Error"),
    }
}

pub fn delivery_label(delivery: DeliveryState) -> &'static str {
    match delivery {
        DeliveryState::Queued => "Queued",
        DeliveryState::Dispatched => "Dispatched",
        DeliveryState::Received => "Received",
        DeliveryState::Uncertain => "Delivery uncertain",
        DeliveryState::Blocked => "Blocked",
    }
}

/// `text` as a sentence: trimmed, first letter capitalized, ending with `.`, `!` or `?`.
pub fn sentence(text: &str) -> String {
    let text = text.trim();
    let mut chars = text.chars();
    let mut out: String = match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => return String::new(),
    };
    if !out.ends_with(['.', '!', '?']) {
        out.push('.');
    }
    out
}

pub fn mode_label(mode: DeliveryMode) -> &'static str {
    match mode {
        DeliveryMode::Prompt => "Prompt",
        DeliveryMode::Steer => "Steer",
        DeliveryMode::FollowUp => "Follow-up",
    }
}

pub fn mode_explanation(mode: DeliveryMode) -> &'static str {
    match mode {
        DeliveryMode::Prompt => "Starts a turn when the agent is idle.",
        DeliveryMode::Steer => "Delivered after the current tools finish.",
        DeliveryMode::FollowUp => "Delivered after the agent finishes its current work.",
    }
}

pub fn role_label(role: ActivityRole, tool_name: Option<&str>) -> String {
    match role {
        ActivityRole::User => "You".to_owned(),
        ActivityRole::Assistant => "Agent".to_owned(),
        ActivityRole::Thinking => "Thinking".to_owned(),
        ActivityRole::Tool => tool_name.unwrap_or("Tool").to_owned(),
        ActivityRole::System => "System".to_owned(),
    }
}

pub fn candidate_status(status: CandidateStatus) -> &'static str {
    match status {
        CandidateStatus::Current => "current",
        CandidateStatus::Historical => "historical",
        CandidateStatus::Invalidated => "invalidated",
    }
}

pub fn approval_label(state: ApprovalState) -> &'static str {
    match state {
        ApprovalState::Valid => "Approval valid for the current candidate and target",
        ApprovalState::Consumed => "Approval consumed by integration",
        ApprovalState::Invalidated => "Approval invalidated — the candidate or target changed",
    }
}

pub fn scope_label(scope: SearchScope) -> &'static str {
    match scope {
        SearchScope::Objectives => "Objectives",
        SearchScope::Files => "Files",
        SearchScope::Content => "Content",
    }
}

pub fn side_label(side: Side) -> &'static str {
    match side {
        Side::Old => "old side",
        Side::New => "new side",
    }
}

pub fn basis_label(basis: &Basis, detail: Option<&ObjectiveDetail>) -> String {
    let ordinal = |id: &CandidateId| {
        detail
            .and_then(|d| d.candidates.iter().find(|c| &c.candidate_id == id))
            .map_or_else(|| id.short().to_owned(), |c| c.ordinal.to_string())
    };
    match basis {
        Basis::Working => "Working inspection".to_owned(),
        Basis::Candidate { candidate_id } => format!("Candidate {}", ordinal(candidate_id)),
        Basis::Since {
            from_candidate_id,
            to_candidate_id,
        } => format!(
            "Since previous review (Candidate {} → {})",
            ordinal(from_candidate_id),
            ordinal(to_candidate_id)
        ),
    }
}

/// The line under the version selector and its full text for the tooltip. The selector already
/// names the version, so the line says only what it is compared with.
pub fn version_line(
    basis: &Basis,
    service_label: &str,
    candidate_status: Option<CandidateStatus>,
    target: &TargetRef,
) -> (String, String) {
    let short_target = target.label();
    let full_target = format!("{} at {}", target.branch, target.commit.hex);
    match basis {
        Basis::Working => (
            format!("Compared with {short_target}, may still change"),
            format!(
                "{service_label}: working capture of ongoing work, which may still change. Compared with {full_target}."
            ),
        ),
        Basis::Candidate { .. } => (
            format!("Compared with {short_target}"),
            format!(
                "{service_label}: frozen candidate ({}). Compared with {full_target}.",
                candidate_status.map_or("frozen", self::candidate_status)
            ),
        ),
        Basis::Since { .. } => (
            format!(
                "May include changes from refreshing against {}",
                target.branch
            ),
            format!(
                "{service_label}: the difference between two frozen candidates. It may include changes that came from refreshing against {full_target}, and it does not say which lines answer which feedback."
            ),
        ),
    }
}

/// Where a reference points: the file, the version and the line, as one line of text.
pub fn reference_label(reference: &Reference, detail: Option<&ObjectiveDetail>) -> String {
    format!(
        "{}, {}",
        reference.path.display,
        reference_place(reference, detail)
    )
}

/// The version and line a reference points at, without its file.
pub fn reference_place(reference: &Reference, detail: Option<&ObjectiveDetail>) -> String {
    let version = match &reference.version {
        ReferenceVersion::Working { .. } => basis_label(&Basis::Working, detail),
        ReferenceVersion::Candidate { candidate_id } => basis_label(
            &Basis::Candidate {
                candidate_id: candidate_id.clone(),
            },
            detail,
        ),
    };
    match (reference.line_hint, reference.side) {
        (Some(line), Side::New) => format!("{version}, line {line}"),
        (Some(line), Side::Old) => format!("{version}, old line {line}"),
        (None, Side::New) => version,
        (None, Side::Old) => format!("{version}, old side"),
    }
}

/// Everything that identifies a reference, for the tooltip of its label.
pub fn reference_details(reference: &Reference, detail: Option<&ObjectiveDetail>) -> String {
    let mut details = reference_label(reference, detail);
    if let ReferenceVersion::Working { capture_id } = &reference.version {
        let _ = write!(details, ", capture {}", capture_id.short());
    }
    let _ = write!(
        details,
        ", {}, bytes {}–{}",
        side_label(reference.side),
        reference.byte_start,
        reference.byte_end
    );
    details
}

/// Where feedback goes, and the identifiers behind it for the tooltip.
pub fn destination_label(session: &SessionInfo) -> (String, String) {
    (
        format!(
            "{}, session {}",
            session.model.id,
            session.session_id.short()
        ),
        format!(
            "Agent Session {}, model {}, association revision {}, execution generation {}",
            session.session_id.as_str(),
            session.model.label(),
            session.association_revision,
            session.execution_generation
        ),
    )
}

pub fn command_line(argv: &[String]) -> String {
    argv.iter()
        .map(|arg| {
            if arg.is_empty()
                || arg
                    .chars()
                    .any(|c| c.is_whitespace() || "'\"\\$`".contains(c))
            {
                format!("'{}'", arg.replace('\'', "'\\''"))
            } else {
                arg.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn split_argv(input: &str) -> Result<Vec<String>, &'static str> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_arg = false;
    let mut chars = input.chars();
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                in_arg = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(ch) => current.push(ch),
                        None => return Err("Unclosed single quote"),
                    }
                }
            }
            '"' => {
                in_arg = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(ch @ ('"' | '\\')) => current.push(ch),
                            Some(ch) => {
                                current.push('\\');
                                current.push(ch);
                            }
                            None => return Err("Unclosed double quote"),
                        },
                        Some(ch) => current.push(ch),
                        None => return Err("Unclosed double quote"),
                    }
                }
            }
            '\\' => {
                in_arg = true;
                current.push(chars.next().ok_or("Trailing backslash")?);
            }
            c if c.is_whitespace() => {
                if in_arg {
                    args.push(std::mem::take(&mut current));
                    in_arg = false;
                }
            }
            c => {
                in_arg = true;
                current.push(c);
            }
        }
    }
    if in_arg {
        args.push(current);
    }
    if args.is_empty() {
        return Err("Enter a command to run");
    }
    Ok(args)
}

const JOURNEY_STEPS: [&str; 5] = [
    "Inspect",
    "Feedback",
    "Agent revision",
    "Review",
    "Integrate",
];

/// Where the collaboration stands: the current step, and the whole list for its tooltip. None
/// before the work starts and once it ended without an integration.
pub fn journey(detail: &ObjectiveDetail, has_inputs: bool) -> Option<(String, String)> {
    let summary = &detail.summary;
    let current = match summary.lifecycle {
        _ if summary.attention == Attention::Archived && !summary.lifecycle.is_archived() => {
            return None;
        }
        Lifecycle::Defined | Lifecycle::Discarded | Lifecycle::CompletedNoChanges => return None,
        Lifecycle::Integrated => JOURNEY_STEPS.len(),
        Lifecycle::Approved => 4,
        Lifecycle::Frozen => 3,
        Lifecycle::Active => {
            let running = matches!(
                summary.execution.state,
                ExecutionState::Running | ExecutionState::Starting
            );
            if running && has_inputs {
                2
            } else {
                usize::from(detail.unsent_drafts > 0)
            }
        }
    };
    let short = JOURNEY_STEPS.get(current).map_or_else(
        || "✓ Integrated".to_owned(),
        |step| format!("Step {} of {}: {step}", current + 1, JOURNEY_STEPS.len()),
    );
    let mut full = String::new();
    for (index, step) in JOURNEY_STEPS.iter().enumerate() {
        let state = match index.cmp(&current) {
            std::cmp::Ordering::Less => " (done)",
            std::cmp::Ordering::Equal => " (current)",
            std::cmp::Ordering::Greater => "",
        };
        let _ = writeln!(full, "{}. {step}{state}", index + 1);
    }
    full.push_str("Steps can repeat.");
    Some((short, full))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presentation::state::model::{ArtifactDigest, CaptureId, GitId, RepoPath};

    #[test]
    fn the_journey_names_one_step_and_lists_the_rest_for_its_tooltip() {
        use crate::presentation::test_fixture;
        let details = test_fixture::details();
        let of = |lifecycle| {
            let mut detail = details
                .iter()
                .find(|d| d.summary.objective_id.as_str() == test_fixture::SECOND_OBJECTIVE)
                .unwrap()
                .clone();
            detail.summary.lifecycle = lifecycle;
            detail
        };
        let short = |lifecycle| journey(&of(lifecycle), false).map(|(short, _)| short);
        assert_eq!(
            journey(&of(Lifecycle::Frozen), false),
            Some((
                "Step 4 of 5: Review".to_owned(),
                "1. Inspect (done)\n2. Feedback (done)\n3. Agent revision (done)\n\
                 4. Review (current)\n5. Integrate\nSteps can repeat."
                    .to_owned()
            ))
        );
        assert_eq!(
            short(Lifecycle::Active).as_deref(),
            Some("Step 1 of 5: Inspect")
        );
        assert_eq!(
            short(Lifecycle::Integrated).as_deref(),
            Some("✓ Integrated")
        );
        assert_eq!(short(Lifecycle::Defined), None);
        assert_eq!(short(Lifecycle::Discarded), None);
        let mut detail = of(Lifecycle::Active);
        detail.unsent_drafts = 1;
        assert_eq!(journey(&detail, false).unwrap().0, "Step 2 of 5: Feedback");
        detail.summary.execution.state = ExecutionState::Running;
        assert_eq!(
            journey(&detail, true).unwrap().0,
            "Step 3 of 5: Agent revision"
        );
    }

    #[test]
    fn byte_sizes_use_binary_units() {
        assert_eq!(byte_size(812), "812 bytes");
        assert_eq!(byte_size(4096), "4.0 KiB");
        assert_eq!(byte_size((65 << 20) + (1 << 19)), "65.5 MiB");
        assert_eq!(byte_size(1 << 30), "1.0 GiB");
        assert_eq!(byte_size((1 << 20) - 52), "1023.9 KiB");
        assert_eq!(byte_size((1 << 20) - 51), "1.0 MiB");
        assert_eq!(byte_size((1 << 30) - 1), "1.0 GiB");
    }

    #[test]
    fn durations_stay_below_the_next_unit() {
        let label = |ms| duration_label(Timestamp(0), Timestamp(ms));
        assert_eq!(label(999), "999 ms");
        assert_eq!(label(1_000), "1.0 s");
        assert_eq!(label(59_999), "59.9 s");
        assert_eq!(label(60_000), "1 min 0 s");
    }

    #[test]
    fn argv_splitting_without_a_shell() {
        assert_eq!(
            split_argv("git diff --check").unwrap(),
            ["git", "diff", "--check"]
        );
        assert_eq!(
            split_argv(r#"npm test -- --grep "retry \"timeout\"" 'a b' c\ d"#).unwrap(),
            [
                "npm",
                "test",
                "--",
                "--grep",
                "retry \"timeout\"",
                "a b",
                "c d"
            ]
        );
        assert_eq!(split_argv("echo ''").unwrap(), ["echo", ""]);
        assert!(split_argv("  ").is_err());
        assert!(split_argv("echo 'x").is_err());
    }

    #[test]
    fn relative_time_labels() {
        let now = Timestamp(10_000_000);
        assert_eq!(relative_time(now, Timestamp(now.0 - 5_000)), "just now");
        assert_eq!(
            relative_time(now, Timestamp(now.0 - 12 * 60_000)),
            "12 min ago"
        );
        assert_eq!(relative_time(now, Timestamp(now.0 - 119_000)), "1 min ago");
        assert_eq!(
            relative_time(now, Timestamp(now.0 - 3_599_000)),
            "59 min ago"
        );
        assert_eq!(
            relative_time(now, Timestamp(now.0 - 2 * 3_600_000)),
            "2 hours ago"
        );
    }

    #[test]
    fn version_line_adds_only_what_the_selector_does_not_say() {
        let target = TargetRef {
            branch: "main".into(),
            commit: GitId::sha1("86fc063aaaabbbbccccddddeeeeffff000011112"),
        };
        let (short, full) =
            version_line(&Basis::Working, "working capture bfe258b0", None, &target);
        assert_eq!(short, "Compared with main@86fc063, may still change");
        assert!(full.contains("working capture bfe258b0"));
        assert!(full.contains(&target.commit.hex));
        let candidate = Basis::Candidate {
            candidate_id: CandidateId::new("c1"),
        };
        for status in [
            CandidateStatus::Current,
            CandidateStatus::Historical,
            CandidateStatus::Invalidated,
        ] {
            let (short, full) =
                version_line(&candidate, "Candidate 2 — frozen", Some(status), &target);
            assert_eq!(short, "Compared with main@86fc063");
            assert!(!short.contains("Candidate"));
            assert!(full.contains("Candidate 2 — frozen"));
            assert!(full.contains(candidate_status(status)));
        }
        let since = Basis::Since {
            from_candidate_id: CandidateId::new("c1"),
            to_candidate_id: CandidateId::new("c2"),
        };
        let (short, full) = version_line(&since, "Since previous review", None, &target);
        assert_eq!(short, "May include changes from refreshing against main");
        assert!(full.contains(&target.commit.hex));
    }

    #[test]
    fn a_reference_names_its_file_version_and_line_and_keeps_the_bytes_in_the_details() {
        let mut reference = Reference {
            artifact_digest: ArtifactDigest::new("digest"),
            path: RepoPath::utf8("src/a.rs"),
            version: ReferenceVersion::Working {
                capture_id: CaptureId::new("bfe258b0-0000"),
            },
            side: Side::New,
            byte_start: 0,
            byte_end: 59,
            selected_text: "x".into(),
            line_hint: Some(1),
        };
        assert_eq!(
            reference_label(&reference, None),
            "src/a.rs, Working inspection, line 1"
        );
        let details = reference_details(&reference, None);
        assert!(details.contains("capture bfe258b0"), "{details}");
        assert!(details.contains("new side, bytes 0–59"), "{details}");
        reference.version = ReferenceVersion::Candidate {
            candidate_id: CandidateId::new("c1"),
        };
        reference.side = Side::Old;
        assert_eq!(
            reference_place(&reference, None),
            "Candidate c1, old line 1"
        );
        reference.line_hint = None;
        assert_eq!(reference_place(&reference, None), "Candidate c1, old side");
    }

    #[test]
    fn sentences_are_capitalized_and_terminated() {
        assert_eq!(sentence(" not connected "), "Not connected.");
        assert_eq!(sentence("Done."), "Done.");
        assert_eq!(sentence("why?"), "Why?");
        assert_eq!(sentence(""), "");
    }

    #[test]
    fn command_line_quotes_only_when_needed() {
        let argv = vec!["npm".to_owned(), "run".to_owned(), "a b".to_owned()];
        assert_eq!(command_line(&argv), "npm run 'a b'");
    }
}
