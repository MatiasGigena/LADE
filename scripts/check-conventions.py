#!/usr/bin/env python3
"""Fail on repository conventions that were once prose: hardcoded keys, crates outside the workspace lints, grab-bag
or "compat" module names. `--self-test` proves each rule fires on a synthetic tree."""
from pathlib import Path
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


RULES = (keybindings, workspace_lints, module_names)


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
        found = run(Path(__file__).resolve().parent.parent)
        if found:
            raise SystemExit('\n'.join(found))
        print('conventions ok')
