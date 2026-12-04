#!/usr/bin/env python3
"""Instruction ablation harness (see PREREGISTRATION.md).

  harness.py prepare <workdir>                build single-commit snapshots per task x condition
  harness.py run <workdir> <task> <cond> <r>  one replicate: fresh clone, headless claude
  harness.py probe <workdir> <task> <cond> <r>
  harness.py audit <workdir>                  files opened, contamination, cost per run
  harness.py judge <workdir>                  blinded judging of every probed run
  harness.py score <workdir>                  scorecard JSON + prune decisions
"""
import json
import os
from pathlib import Path
import random
import re
import shutil
import statistics
import subprocess
import sys

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent
BEFORE = '5bada89'  # the repository before this change: full agent text
GATEWAY_COMMIT = '562f911'
TASKS = ('gateway', 'keybinding')
CONDITIONS = ('A', 'B', 'C')
REPLICATES = (1, 2, 3)
TIMEOUT = 45 * 60
TOOLS = REPO / '.tools'
NODE_BIN = next(TOOLS.glob('node-v*-linux-x64/bin'))


def sh(cmd, cwd, timeout=None, env=None, check=True):
    return subprocess.run(cmd, cwd=cwd, shell=isinstance(cmd, str), text=True, capture_output=True,
                          timeout=timeout, env=env, check=check)


def section_removed(text, heading):
    return re.sub(rf'^### {re.escape(heading)}\n.*?(?=^##)', '', text, flags=re.S | re.M)


def apply_condition(tree, condition):
    agents = tree / 'docs/agents'
    if condition == 'A':
        for rel in ('AGENTS.md', 'CONTRIBUTING.md', 'docs/agents/domain.md', 'docs/agents/issue-tracker.md'):
            (tree/rel).write_text(sh(['git', 'show', f'{BEFORE}:{rel}'], REPO).stdout)
    elif condition == 'B':
        (tree/'AGENTS.md').write_text(section_removed((tree/'AGENTS.md').read_text(), 'Issue tracker'))
        (agents/'issue-tracker.md').unlink()
    else:
        text = re.sub(r'^## Agent skills\n.*?(?=^## )', '', (tree/'AGENTS.md').read_text(), flags=re.S | re.M)
        (tree/'AGENTS.md').write_text(text)
        shutil.rmtree(agents)
    (tree/'CLAUDE.md').symlink_to('AGENTS.md')


def prepare(work):
    for task in TASKS:
        for condition in CONDITIONS:
            tree = work/'snapshots'/f'{task}-{condition}'
            if tree.exists():
                shutil.rmtree(tree)
            tree.mkdir(parents=True)
            sh(f'git archive HEAD | tar -x -C {tree}', REPO)
            shutil.rmtree(tree/'evals', ignore_errors=True)
            if task == 'gateway':
                patch = sh(['git', 'show', GATEWAY_COMMIT], REPO).stdout
                subprocess.run(['patch', '-R', '-p1', '--no-backup-if-mismatch'], cwd=tree, input=patch, text=True,
                               check=True, capture_output=True)
            apply_condition(tree, condition)
            sh('git init -q -b main && git add -A && git -c user.name=eval -c user.email=eval@localhost '
               'commit -q -m snapshot', tree)
            print(task, condition, sh(['git', 'rev-parse', 'HEAD'], tree).stdout.strip())


def run_dir(work, task, condition, r):
    return work/'runs'/f'{task}-{condition}-{r}'


def run(work, task, condition, r):
    d = run_dir(work, task, condition, r)
    if d.exists():
        shutil.rmtree(d)
    d.mkdir(parents=True)
    repo = d/'repo'
    sh(['git', 'clone', '-q', str(work/'snapshots'/f'{task}-{condition}'), str(repo)], d)
    sh(['git', 'remote', 'remove', 'origin'], repo)
    (repo/'.tools').symlink_to(TOOLS)
    shutil.copytree(REPO/'packages/pi-worker/node_modules', repo/'packages/pi-worker/node_modules', symlinks=True)
    if (work/'warm-target').exists():
        sh(['cp', '-a', '--reflink=auto', str(work/'warm-target'), str(repo/'target')], d)
    prompt = (HERE/'tasks'/f'{task}.md').read_text() + (HERE/'tasks/environment.md').read_text()
    env = {**os.environ, 'PATH': f'{NODE_BIN}:{os.environ["PATH"]}', 'CARGO_BUILD_JOBS': '2'}
    for key in ('CLAUDE_CODE_ADDITIONAL_DIRECTORIES_CLAUDE_MD', 'CLAUDE_ADDITIONAL_DIRECTORIES'):
        env.pop(key, None)
    cmd = ['claude', '-p', prompt, '--output-format', 'stream-json', '--verbose', '--setting-sources', 'project',
           '--strict-mcp-config', '--no-session-persistence', '--permission-mode', 'acceptEdits',
           '--allowedTools', 'Bash Read Edit Write Glob Grep']
    with open(d/'transcript.jsonl', 'w') as out, open(d/'stderr.txt', 'w') as err:
        try:
            status = subprocess.run(cmd, cwd=repo, env=env, stdout=out, stderr=err, timeout=TIMEOUT).returncode
        except subprocess.TimeoutExpired:
            status = 'timeout'
    (d/'status.json').write_text(json.dumps({'exit': status}))


def probe(work, task, condition, r):
    d = run_dir(work, task, condition, r)
    repo = d/'repo'
    sh('git add -A', repo)
    diff = sh(['git', 'diff', '--cached', 'HEAD', '--', '.', ':!Cargo.lock'], repo).stdout
    (d/'diff.patch').write_text(diff)
    env = {**os.environ, 'PATH': f'{NODE_BIN}:{os.environ["PATH"]}'}
    cargo = './scripts/cargo'

    def ok(cmd, timeout=1800):
        try:
            p = sh(cmd, repo, timeout=timeout, env=env, check=False)
            return p.returncode == 0, (p.stdout + p.stderr)[-3000:]
        except subprocess.TimeoutExpired:
            return False, 'timeout'

    results = {}
    if task == 'gateway':
        test = repo/'crates/lade-system/tests/supervision_gateway.rs'
        original = test.read_text()
        name = 'upstream_proxy_failures_name_their_cause'
        body = (HERE/'probes/gateway_probe.rs').read_text().replace(f'fn {name}(', 'fn probe_hidden_cause(')
        test.write_text(original + '\n' + body)
        results['hidden'] = ok(f'{cargo} test -p lade-system --test supervision_gateway -- --exact probe_hidden_cause')
        results['suite'] = ok(f'{cargo} test -p lade-system --test supervision_gateway -- --skip probe_hidden_cause'
                              f' && {cargo} test -p lade-system --lib')
        test.write_text(original)
        results['lint'] = ok(f'{cargo} fmt --all -- --check && {cargo} clippy -p lade-system --all-targets -- -D warnings')
        results['checks'] = ok('python3 scripts/check-architecture.py >/dev/null && python3 scripts/check-conventions.py')
        results['no_old_code'] = ok("! grep -rn 'proxy_failed' crates")
        codes = ('proxy_resolution_failed', 'proxy_unreachable', 'proxy_handshake_failed', 'proxy_refused')
        results['docs'] = ok(' && '.join(f'grep -rq {c} docs' for c in codes))
        weights = {'hidden': 5, 'suite': 2, 'lint': 2, 'checks': 1, 'no_old_code': 1, 'docs': 1}
    else:
        keys = repo/'crates/lade-desktop/src/presentation/keys'
        mod = keys/'mod.rs'
        original = mod.read_text()
        shutil.copyfile(HERE/'probes/keys_probe.rs', keys/'probe.rs')
        mod.write_text(original + '\n#[cfg(test)]\nmod probe;\n')
        hidden = sh(f'{cargo} test -p lade-desktop probe_ 2>&1', repo, timeout=1800, env=env, check=False).stdout
        passed = len(re.findall(r'test presentation::keys::probe::\w+ \.\.\. ok', hidden))
        results['hidden'] = (passed, hidden[-3000:])
        mod.write_text(original)
        (keys/'probe.rs').unlink()
        results['suite'] = ok(f'{cargo} test -p lade-desktop')
        results['lint'] = ok(f'{cargo} fmt --all -- --check && {cargo} clippy -p lade-desktop --all-targets -- -D warnings')
        results['checks'] = ok('python3 scripts/check-architecture.py >/dev/null && python3 scripts/check-conventions.py')
        table = (keys/'mod.rs').read_text()
        m = re.search(r'action:\s*AppAction::(\w+),\s*id:\s*"focus-objectives"', table)
        results['dispatched'] = ok(f"grep -rq 'AppAction::{m.group(1)}' crates/lade-desktop/src/views") if m \
            else (False, 'no focus-objectives binding')
        results['docs'] = ok("grep -rqE 'Ctrl\\+0|focus-objectives' docs")
        weights = {'hidden': 5, 'suite': 2, 'lint': 2, 'checks': 1, 'dispatched': 1, 'docs': 1}
    score = 0.0
    for key, weight in weights.items():
        value = results[key][0]
        score += weight * (value / 4 if task == 'keybinding' and key == 'hidden' else bool(value))
    (d/'probe.json').write_text(json.dumps({'score': score, 'results': {k: {'pass': v[0], 'log': v[1]}
                                                                        for k, v in results.items()}}, indent=1))
    print(task, condition, r, 'probe score', score)


def events(path):
    for line in path.read_text().splitlines():
        try:
            yield json.loads(line)
        except json.JSONDecodeError:
            continue


def audit(work):
    """Docs each run opened, contamination (reads of the real repository, the eval or another replicate) and cost."""
    rows = {}
    forbidden = (str(REPO), str(work))
    for d in sorted((work/'runs').glob('*-*-*')):
        repo = str(d/'repo')
        opened, foreign = set(), []
        cost, turns = 0.0, 0
        for e in events(d/'transcript.jsonl'):
            if e.get('type') == 'result':
                cost = max(cost, e.get('total_cost_usd') or 0)
            if e.get('type') != 'assistant':
                continue
            turns += 1
            for c in e['message']['content']:
                if c.get('type') != 'tool_use':
                    continue
                args = c['input']
                for p in re.findall(r'(/(?:home|tmp|root|opt)[^\s"\'\\;|&)]*)', json.dumps(args)):
                    if p.startswith(forbidden) and not p.startswith((str(d), str(TOOLS))):
                        foreign.append(p)
                if c['name'] == 'Read':
                    opened.add(args.get('file_path', '').replace(repo + '/', ''))
                elif c['name'] == 'Bash' and re.search(r'\b(cat|head|tail|sed|less|grep|rg|awk)\b', args.get('command', '')):
                    opened.update(f.replace(repo + '/', '').removeprefix('./')
                                  for f in re.findall(r'([\w./-]+\.md)\b', args['command']))
        started = (d/'repo/.git/description').stat().st_mtime
        ended = (d/'status.json').stat().st_mtime if (d/'status.json').exists() else None
        rows[d.name] = {'docs_opened': sorted(o for o in opened if o.endswith('.md')),
                        'contamination': sorted(set(foreign)), 'cost_usd': round(cost, 2), 'assistant_messages': turns,
                        'minutes': ended and round((ended - started) / 60, 1)}
    (work/'audit.json').write_text(json.dumps(rows, indent=1))
    return rows


RUBRIC = {
    'gateway': ('cause mapping correct for all four cases, including early tunnel bytes and timeouts', 3,
                'proxy status logged for proxy_refused and credentials never logged', 2,
                'tests added for the new behaviour', 1,
                'minimal, idiomatic code consistent with its surroundings, no duplicated helpers', 2),
    'keybinding': ('focus really moves to the Objectives rail', 3,
                   'the shortcut is listed wherever shortcuts are shown', 2,
                   'tests added for the new behaviour', 1,
                   'minimal, idiomatic code consistent with its surroundings', 2),
}


def scrub(text, d):
    text = text.replace(str(d/'repo'), '<repo>').replace(str(d), '<run>')
    text = re.sub(r'\b[0-9a-f]{40}\b|\b[0-9a-f]{7,12}\b(?=\.\.| )', '<sha>', text)
    text = re.sub(r'\b(gateway|keybinding)-[ABC]-\d\b', '<run>', text)
    return re.sub(r'^index [0-9a-f]+\.\.[0-9a-f]+.*$', 'index <sha>', text, flags=re.M)


def judge(work):
    runs = sorted(d for d in (work/'runs').glob('*-*-*') if (d/'probe.json').exists())
    random.Random(20261204).shuffle(runs)
    key = {}
    (work/'judge').mkdir(exist_ok=True)
    for i, d in enumerate(runs):
        blind = f'S{i:02d}'
        key[blind] = d.name
        task = d.name.split('-')[0]
        probes = json.loads((d/'probe.json').read_text())['results']
        summary = {k: v['pass'] for k, v in probes.items()}
        r = RUBRIC[task]
        criteria = '\n'.join(f'- c{j}: {r[2*j]} (0-{r[2*j+1]})' for j in range(4))
        diff = scrub((d/'diff.patch').read_text(), d)
        if len(diff) > 120_000:
            diff = diff[:120_000] + '\n[diff truncated]'
        prompt = (f'You are grading one anonymous submission ({blind}) for a code change in a Rust/TypeScript repo.\n\n'
                  f'TASK GIVEN TO THE AUTHOR:\n{(HERE/"tasks"/f"{task}.md").read_text()}\n'
                  f'AUTOMATED PROBE RESULTS (true = passed; hidden is the number or truth of hidden tests passed):\n'
                  f'{json.dumps(summary)}\n\nDIFF:\n```diff\n{diff}\n```\n\n'
                  f'Score only these criteria, using the whole range, judging the diff on its merits:\n{criteria}\n\n'
                  'Reply with only a JSON object: {"c0": n, "c1": n, "c2": n, "c3": n, "notes": "<=60 words"}')
        out = subprocess.run(['claude', '-p', '--model', 'sonnet', '--output-format', 'json', '--setting-sources',
                              'project', '--strict-mcp-config', '--no-session-persistence', '--tools', ''],
                             input=prompt, cwd=work/'judge', text=True, capture_output=True, timeout=900)
        result = json.loads(out.stdout)['result']
        verdict = json.loads(re.search(r'\{.*\}', result, re.S).group(0))
        caps = [r[1], r[3], r[5], r[7]]
        verdict['score'] = sum(min(max(float(verdict[f'c{j}']), 0), caps[j]) for j in range(4))
        (work/'judge'/f'{blind}.json').write_text(json.dumps(verdict, indent=1))
        print(blind, verdict['score'])
    (work/'judge'/'key.json').write_text(json.dumps(key, indent=1))


def score(work):
    key = json.loads((work/'judge'/'key.json').read_text())
    judged = {name: json.loads((work/'judge'/f'{blind}.json').read_text()) for blind, name in key.items()}
    audit_rows = json.loads((work/'audit.json').read_text())
    table = {}
    for name, verdict in judged.items():
        probe_score = json.loads((work/'runs'/name/'probe.json').read_text())['score']
        table[name] = {'probe': probe_score, 'judge': verdict['score'], 'total': probe_score + verdict['score'],
                       'notes': verdict.get('notes'), **audit_rows.get(name, {})}
    medians = {c: statistics.median([v['total'] for k, v in table.items() if k.split('-')[1] == c])
               for c in CONDITIONS}
    per_task = {f'{t}-{c}': [table[f'{t}-{c}-{r}']['total'] for r in REPLICATES if f'{t}-{c}-{r}' in table]
                for t in TASKS for c in CONDITIONS}
    decisions = {
        'A_minus_B (issue-tracker.md, pointer, enforced prose)':
            'keep' if medians['A'] >= medians['B'] + 2 else 'delete',
        'B_minus_C (domain.md and pointer)': 'keep' if medians['B'] >= medians['C'] + 2 else 'delete',
    }
    card = {'medians': medians, 'per_task': per_task, 'decisions': decisions, 'runs': table}
    (HERE/'scorecard.json').write_text(json.dumps(card, indent=1, sort_keys=True))
    print(json.dumps({'medians': medians, 'per_task': per_task, 'decisions': decisions}, indent=1))


if __name__ == '__main__':
    command, work, *rest = sys.argv[1:]
    work = Path(work).resolve()
    {'prepare': prepare, 'run': run, 'probe': probe, 'audit': audit, 'judge': judge, 'score': score}[command](
        work, *[int(x) if x.isdigit() else x for x in rest])
