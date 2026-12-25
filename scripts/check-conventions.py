#!/usr/bin/env python3
"""Fail on repository conventions that were once prose: hardcoded keys, crates outside the workspace lints, grab-bag
or "compat" module names, process/thread/SQL ownership, docs citing tests that no longer exist, design.md's type
and spacing tokens, and documented queue bounds that differ from the code. `--self-test`
proves each rule fires on a synthetic tree."""
from pathlib import Path
import math
import re
import sys
import tempfile
import tomllib

DESKTOP = 'crates/lade-desktop/src'
KEYMAP = f'{DESKTOP}/presentation/keys/'
# Raw key events are allowed only where keys are passed through to the contained terminal's PTY, not app shortcuts.
RAW_KEY_PASSTHROUGH = {f'{DESKTOP}/views/terminal.rs'}
ACCEL_LITERAL = re.compile(r'"<(?:Control|Ctrl|Shift|Alt|Primary|Super|Meta|Hyper)>')
PARSE_LITERAL = re.compile(r'\bparse_string\s*\(\s*"')
RAW_KEYS = re.compile(r'\b(?:EventControllerKey|connect_key_pressed|connect_key_released|set_accels_for_action)\b|\bgdk::Key\b')
BANNED_MODULE = re.compile(r'^(?:common|utils?|helpers?|manager|misc|compat)$')
# Only the hardened Git builder, the sandbox, supervision and the desktop's service launcher start processes.
PROCESS_OWNERS = ('crates/lade-system/src/adapters/git/command.rs', 'crates/lade-system/src/adapters/sandbox/',
                  'crates/lade-system/src/supervision/', 'crates/lade-desktop/src/transport/connection.rs')
SPAWN = re.compile(r'(?<![A-Za-z_])Command::new\s*\(')
THREAD = re.compile(r'\bthread::(?:spawn|Builder)\b')
SQL = re.compile(r'"\s*(?:SELECT|INSERT|UPDATE|DELETE|CREATE|PRAGMA|ALTER|DROP)\s')
TEST_REF = re.compile(r'`?([A-Za-z0-9_]+\.rs)::([a-z_][a-z0-9_]*)`?')
STYLE = f'{DESKTOP}/assets/style.css'
MIN_FONT_PX = 12
BOX_GAP = re.compile(r'\b(?:[hv]box|set_spacing)\(\s*(\d+)\s*\)|\bBox::new\([^,()]+,\s*(\d+)\s*\)')
TRANSPORT = 'crates/lade-system/src/transport/mod.rs'
LADED = 'crates/lade-system/src/bin/laded.rs'
USER_GUIDE = 'docs/user-guide.md'
# The rules reading these skip a missing file, which only the self-test's partial trees may lack.
REQUIRED = (LADED, f'{KEYMAP}mod.rs', USER_GUIDE, STYLE, TRANSPORT)
QUEUE_DOCS = ('docs/implementation/protocol-v1.md', 'docs/implementation/service.md')


def production(path):
    """A Rust file's text before its `#[cfg(test)] mod tests`, or None for a test-only file."""
    if path.name == 'tests.rs' or 'tests' in path.parts:
        return None
    return re.split(r'#\[cfg\(test\)\]\s*mod\s+\w+\s*\{', path.read_text())[0]


def keybindings(root):
    errors = []
    for path in sorted((root/DESKTOP).rglob('*.rs')):
        rel = path.relative_to(root).as_posix()
        if rel.startswith(KEYMAP):
            continue
        text = path.read_text()
        if ACCEL_LITERAL.search(text) or PARSE_LITERAL.search(text):
            errors.append(f'hardcoded shortcut (add it to DEFAULT_APP_KEYBINDINGS in {KEYMAP}mod.rs): {rel}')
        if rel not in RAW_KEY_PASSTHROUGH and RAW_KEYS.search(text):
            errors.append(f'raw key handling outside the keymap (add an AppAction to DEFAULT_APP_KEYBINDINGS): {rel}')
    return errors


def workspace_lints(root):
    members = tomllib.loads((root/'Cargo.toml').read_text())['workspace']['members']
    return [f'crate does not inherit [workspace.lints] (add `[lints]\\nworkspace = true`): {member}/Cargo.toml'
            for member in members
            if tomllib.loads((root/member/'Cargo.toml').read_text()).get('lints', {}).get('workspace') is not True]


def module_names(root):
    errors = []
    sources = [p for p in (root/'crates').glob('*/src/**/*.rs')] + list((root/'packages/pi-worker/src').rglob('*.ts'))
    for path in sorted(sources):
        rel = path.relative_to(root)
        names = [path.stem] + [part for part in rel.parent.parts]
        if any(BANNED_MODULE.match(name) for name in names):
            errors.append(f'grab-bag or "compat" module name (name it after what it owns): {rel.as_posix()}')
    return errors


def ownership(root):
    errors = []
    for path in sorted((root/'crates').glob('*/src/**/*.rs')):
        rel = path.relative_to(root).as_posix()
        text = production(path)
        if text is None:
            continue
        if SPAWN.search(text) and not rel.startswith(PROCESS_OWNERS):
            errors.append(f'process started outside its owners (use the Git builder or supervision): {rel}')
        if rel.startswith('crates/lade-desktop/src/') and not rel.startswith('crates/lade-desktop/src/transport/') \
                and THREAD.search(text):
            errors.append(f'desktop thread outside transport/ (GTK state is single-threaded): {rel}')
        if rel.startswith('crates/lade-system/src/') and not rel.startswith('crates/lade-system/src/storage/') \
                and SQL.search(text):
            errors.append(f'SQL outside storage/: {rel}')
    return errors


def doc_test_references(root):
    functions = {}
    for path in (root/'crates').glob('*/**/*.rs'):
        functions.setdefault(path.name, set()).update(re.findall(r'\bfn\s+([a-z_][a-z0-9_]*)', path.read_text()))
    errors = []
    for doc in sorted([*root.glob('*.md'), *(root/'docs').rglob('*.md')]):
        for file, name in TEST_REF.findall(doc.read_text()):
            if name not in functions.get(file, ()):
                errors.append(f'{doc.relative_to(root).as_posix()} cites {file}::{name}, which does not exist')
    return errors


def cli_synopsis(root):
    """Every command form in laded's USAGE appears, whitespace-normalised, in service.md's synopsis."""
    source = root/LADED
    doc = root/'docs/implementation/service.md'
    if not source.exists():
        return []
    usage = re.search(r'const USAGE: &str = "usage: (.*?)";', source.read_text(), re.S).group(1)
    forms = [' '.join(form.split()) for form in re.split(r'\n\s*(?=laded )', usage)]
    block = re.search(r'```sh\n(.*?)```', doc.read_text(), re.S).group(1)
    documented = ' '.join(re.sub(r'#.*', '', block).split())
    return [f'{doc.relative_to(root)} synopsis lacks `{form}` (from USAGE in laded.rs)'
            for form in forms if form not in documented]


def user_guide_shortcuts(root):
    """Every default in DEFAULT_APP_KEYBINDINGS is named, as the app labels it, in the user guide."""
    table, guide = root/KEYMAP/'mod.rs', root/USER_GUIDE
    if not table.exists() or not guide.exists():
        return []
    text = ' '.join(guide.read_text().split())
    errors = []
    for binding, default in re.findall(r'id:\s*"([^"]+)",\s*default:\s*"([^"]+)"', table.read_text()):
        key = re.sub(r'<\w+>', '', default)
        key = {'question': '?', 'Return': 'Enter'}.get(key, key.upper() if len(key) == 1 else key)
        label = ''.join({'Control': 'Ctrl+', 'Shift': 'Shift+', 'Alt': 'Alt+'}.get(m, m + '+')
                        for m in re.findall(r'<(\w+)>', default)) + key
        if not re.search(rf'(?<![\w+]){re.escape(label)}(?![\w+])', text):
            errors.append(f'docs/user-guide.md does not list the {binding} shortcut ({label})')
    return errors


def desktop_style(root):
    """design.md: no text below the 12px metadata size, and Fragment Mono always with its ligatures off."""
    style = root/STYLE
    if not style.exists():
        return []
    errors = []
    for selector, body in re.findall(r'([^{}]+)\{([^{}]*)\}', re.sub(r'/\*.*?\*/', '', style.read_text(), flags=re.S)):
        selector = ' '.join(selector.split())
        for size in re.findall(r'font-size:\s*([\d.]+)px', body):
            if float(size) < MIN_FONT_PX:
                errors.append(f'{STYLE}: {selector} sets font-size {size}px, below the {MIN_FONT_PX}px minimum')
        if 'Fragment Mono' in body and not re.search(r'"liga"\s+0,\s*"calt"\s+0', body):
            errors.append(f'{STYLE}: {selector} uses Fragment Mono without font-feature-settings: "liga" 0, "calt" 0')
    return errors


def box_gaps(root):
    """Gaps between desktop widgets come from views::widgets::space, not literals."""
    errors = []
    for path in sorted((root/DESKTOP).rglob('*.rs')):
        text = production(path)
        for match in BOX_GAP.finditer(text or ''):
            if int(match.group(1) or match.group(2)):
                errors.append(f'literal widget gap {match.group(0)} (use views::widgets::space): '
                              f'{path.relative_to(root).as_posix()}')
    return errors


def transport_bounds(root):
    """The documented per-link outbound queue equals MAX_OUTBOUND_FRAMES / MAX_OUTBOUND_BYTES."""
    source = root/TRANSPORT
    if not source.exists():
        return []
    text = source.read_text()
    frames = int(re.search(r'MAX_OUTBOUND_FRAMES: usize = (\d+);', text).group(1))
    factors = re.search(r'MAX_OUTBOUND_BYTES: usize = ([\d *]+);', text).group(1).split('*')
    mib = math.prod(int(f) for f in factors) // (1 << 20)
    errors = []
    for doc in QUEUE_DOCS:
        stated = re.findall(r'(\d+) frames (?:/|or) (\d+) MiB', ' '.join((root/doc).read_text().split()))
        if not stated or any((int(f), int(m)) != (frames, mib) for f, m in stated):
            errors.append(f'{doc} must state the outbound queue as "{frames} frames or {mib} MiB" ({TRANSPORT})')
    return errors


def heading_anchors(path):
    """GitHub's anchors for a Markdown file's headings."""
    anchors, seen = set(), {}
    for heading in re.findall(r'^#{1,6}\s+(.*?)\s*#*$', re.sub(r'```.*?```', '', path.read_text(), flags=re.S), re.M):
        heading = re.sub(r'\[([^\]]*)\]\([^)]*\)', r'\1', heading.replace('`', ''))
        slug = re.sub(r'[^\w\- ]', '', heading.lower()).replace(' ', '-')
        anchors.add(slug if slug not in seen else f'{slug}-{seen[slug]}')
        seen[slug] = seen.get(slug, 0) + 1
    return anchors


def doc_links(root):
    """Relative Markdown links point at files that exist and headings that exist."""
    errors = []
    skip = {'node_modules', 'target', '.git', 'vendor', '.tools', 'evals'}
    for doc in sorted(p for p in root.rglob('*.md') if not skip & set(p.relative_to(root).parts)):
        for link in re.findall(r'\]\(([^)\s]+)\)', re.sub(r'```.*?```', '', doc.read_text(), flags=re.S)):
            if re.match(r'[a-z]+:', link):
                continue
            file, _, anchor = link.partition('#')
            target = (doc.parent/file).resolve() if file else doc
            rel = doc.relative_to(root).as_posix()
            if not target.exists():
                errors.append(f'{rel} links to a missing file: {link}')
            elif anchor and target.suffix == '.md' and anchor not in heading_anchors(target):
                errors.append(f'{rel} links to a missing heading: {link}')
    return errors


RULES = (doc_links, keybindings, workspace_lints, module_names, ownership, doc_test_references, cli_synopsis,
         user_guide_shortcuts, desktop_style, box_gaps, transport_bounds)


def run(root):
    return [error for rule in RULES for error in rule(root)]


def self_test():
    cases = [
        ('clean', {}, 0),
        ('accel literal', {f'{DESKTOP}/views/header.rs': 'let t = "<Control>r";'}, 1),
        ('parse literal', {f'{DESKTOP}/views/header.rs': 'gtk::ShortcutTrigger::parse_string("F5")'}, 1),
        ('raw key controller', {f'{DESKTOP}/views/rail.rs': 'let k = gtk::EventControllerKey::new();'}, 1),
        ('raw keys in terminal passthrough', {f'{DESKTOP}/views/terminal.rs': 'fn f(k: gdk::Key) {}'}, 0),
        ('accel in keymap', {f'{KEYMAP}mod.rs': 'default: "<Control>1",'}, 0),
        ('crate without workspace lints', {'crates/lade-new/Cargo.toml': '[package]\nname = "lade-new"\n'}, 1),
        ('utils module', {'crates/lade-core/src/utils.rs': ''}, 1),
        ('helpers directory', {'crates/lade-system/src/helpers/mod.rs': ''}, 1),
        ('compat worker module', {'packages/pi-worker/src/worker/compat.ts': ''}, 1),
        ('process in service', {'crates/lade-system/src/service/run.rs': 'Command::new("git")'}, 1),
        ('git builder name', {'crates/lade-system/src/service/run.rs': 'GitCommand::new("status")'}, 0),
        ('process in test module', {'crates/lade-system/src/service/run.rs': '#[cfg(test)]\nmod tests {\nCommand::new("x")'}, 0),
        ('process in supervision', {'crates/lade-system/src/supervision/child.rs': 'Command::new(path)'}, 0),
        ('desktop thread in views', {f'{DESKTOP}/views/rail.rs': 'std::thread::spawn(f);'}, 1),
        ('desktop thread in transport', {f'{DESKTOP}/transport/bridge.rs': 'std::thread::spawn(f);'}, 0),
        ('SQL in service', {'crates/lade-system/src/service/jobs.rs': 'conn.execute("DELETE FROM x", [])'}, 1),
        ('SQL in storage', {'crates/lade-system/src/storage/rows.rs': 'conn.execute("DELETE FROM x", [])'}, 0),
        ('stale doc test name', {'docs/a.md': 'Evidence: `gw.rs::gone_test`.', 'crates/lade-core/tests/gw.rs': 'fn kept() {}'}, 1),
        ('stale doc test file', {'docs/a.md': 'Evidence: `gone.rs::kept`.'}, 1),
        ('synopsis missing a command', {'crates/lade-system/src/bin/laded.rs':
         'const USAGE: &str = "usage: laded serve [--x]\n       laded --version";',
         'docs/implementation/service.md': '```sh\nladed serve\n     [--x]   # run\n```'}, 1),
        ('synopsis complete', {'crates/lade-system/src/bin/laded.rs':
         'const USAGE: &str = "usage: laded serve [--x]\n       laded --version";',
         'docs/implementation/service.md': '```sh\nladed --version\nladed serve\n     [--x]   # run\n```'}, 0),
        ('shortcut missing from guide', {f'{KEYMAP}mod.rs': 'id: "focus-x",\n        default: "<Control>0",',
                                         'docs/user-guide.md': 'Keyboard: Ctrl+1 Workbench.'}, 1),
        ('shortcut in guide', {f'{KEYMAP}mod.rs': 'id: "focus-x",\n        default: "<Control><Shift>m",',
                               'docs/user-guide.md': 'Keyboard: Ctrl+Shift+M add\nfeedback.'}, 0),
        ('broken anchor', {'docs/a.md': 'See [b](b.md#imp-011).', 'docs/b.md': '### IMP-011 — Pi compatibility\n'}, 1),
        ('github anchor', {'docs/a.md': 'See [b](b.md#imp-011--pi-compatibility).',
                           'docs/b.md': '### IMP-011 — Pi compatibility\n'}, 0),
        ('missing link target', {'docs/a.md': 'See [c](c.md).'}, 1),
        ('live doc test name', {'docs/a.md': 'Evidence: `gw.rs::kept`.', 'crates/lade-core/tests/gw.rs': 'fn kept() {}'}, 0),
        ('small text', {STYLE: '.dot {\n  font-size: 11px;\n}'}, 1),
        ('mono with ligatures', {STYLE: '.gutter { font-family: "Fragment Mono", monospace; }'}, 1),
        ('mono without ligatures', {STYLE: '/* 9px */ .m { font-family: "Fragment Mono"; font-feature-settings: '
                                           '"liga" 0, "calt" 0; font-size: 12.5px; }'}, 0),
        ('literal gap', {f'{DESKTOP}/views/rail.rs': 'let row = hbox(6);'}, 1),
        ('token and zero gaps', {f'{DESKTOP}/views/rail.rs': 'hbox(space::ITEM); gtk::Box::new(o, 0); vbox(0);'}, 0),
        ('stale queue bound', {TRANSPORT: 'MAX_OUTBOUND_FRAMES: usize = 256;\nMAX_OUTBOUND_BYTES: usize = 8 * 1024 * 1024;',
                               QUEUE_DOCS[0]: 'at most 256 frames or 8 MiB', QUEUE_DOCS[1]: '(128 frames / 8 MiB)'}, 1),
        ('queue bound matches', {TRANSPORT: 'MAX_OUTBOUND_FRAMES: usize = 256;\nMAX_OUTBOUND_BYTES: usize = 8 * 1024 * 1024;',
                                 QUEUE_DOCS[0]: 'at most 256\nframes or 8 MiB', QUEUE_DOCS[1]: '(256 frames / 8 MiB)'}, 0),
    ]
    for name, files, expected in cases:
        with tempfile.TemporaryDirectory(prefix='lade-conventions-') as directory:
            root = Path(directory)
            members = ['crates/lade-core'] + (['crates/lade-new'] if 'crates/lade-new/Cargo.toml' in files else [])
            (root/'Cargo.toml').write_text(f'[workspace]\nmembers = {members!r}\n'.replace("'", '"'))
            base = {'crates/lade-core/Cargo.toml': '[lints]\nworkspace = true\n', f'{DESKTOP}/main.rs': '',
                    'packages/pi-worker/src/worker.ts': ''}
            for rel, text in {**base, **files}.items():
                (root/rel).parent.mkdir(parents=True, exist_ok=True)
                (root/rel).write_text(text)
            errors = run(root)
            assert len(errors) == expected, (name, errors)
            print(f'{name}: {len(errors)} error(s)')
    print(f'{len(cases)} convention cases passed')


if __name__ == '__main__':
    if '--self-test' in sys.argv:
        self_test()
    else:
        root = Path(__file__).resolve().parent.parent
        found = [f'checked file is missing (update its path in {Path(__file__).name}): {path}'
                 for path in REQUIRED if not (root/path).exists()] or run(root)
        if found:
            raise SystemExit('\n'.join(found))
        print('conventions ok')
