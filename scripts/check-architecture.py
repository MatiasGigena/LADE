#!/usr/bin/env python3
"""Fail closed on unreviewed dependency edges, platform imports in the domain, or layer imports inside a crate."""
import json
from pathlib import Path
import re
import subprocess
import sys

root = Path(__file__).resolve().parent.parent
metadata = json.loads(subprocess.check_output([str(root/'scripts/cargo'), 'metadata', '--locked', '--format-version', '1'], cwd=root))
packages = {p['id']: p for p in metadata['packages']}
nodes = {n['id']: n['dependencies'] for n in metadata['resolve']['nodes']}
allowed = {
    'lade-core': set(),
    'lade-protocol': {'serde', 'serde_json', 'sha2'},
    'lade-system': {'lade-core', 'lade-protocol', 'sha2', 'serde_json', 'rusqlite', 'rustix'},
    'lade-desktop': {'lade-protocol', 'gtk4', 'sourceview5'},
}
errors = []
graph = {}
for member in metadata['workspace_members']:
    p = packages[member]
    deps = {d['name'] for d in p['dependencies']}
    graph[p['name']] = sorted(deps)
    if p['name'] not in allowed or deps != allowed[p['name']]:
        errors.append(f"unexpected dependencies: {p['name']}: {sorted(deps)}")
    reachable = set()
    pending = list(nodes[member])
    while pending:
        dep = pending.pop()
        if dep in reachable: continue
        reachable.add(dep)
        pending.extend(nodes[dep])
    names = {packages[d]['name'] for d in reachable}
    if p['name'] == 'lade-desktop' and any(n.startswith(('lade-system', 'lade-core', 'rusqlite', 'sqlx', 'sqlite', 'libsqlite')) for n in names):
        errors.append('client reaches service/domain/storage')
    if p['name'] == 'lade-core' and names:
        errors.append('domain requires external crates')

for path in (root/'crates/lade-core/src').rglob('*.rs'):
    text = path.read_text()
    if re.search(r'\b(?:std|gtk4|rusqlite|sqlx|lade_protocol|lade_system)\s*::|\b(?:extern\s+crate|include!|include_str!|include_bytes!)', text):
        errors.append(f'platform/import boundary: {path.relative_to(root)}')
system_src = root/'crates/lade-system/src'
for layer in ('storage', 'supervision', 'adapters', 'transport', 'support'):
    for path in (system_src/layer).rglob('*.rs'):
        if re.search(r'\bcrate::(?:service\b|\{[^}]*\bservice\b)', path.read_text()):
            errors.append(f'layer boundary (imports service): {path.relative_to(root)}')
for path in (root/'crates/lade-desktop/src/presentation').rglob('*.rs'):
    if re.search(r'\b(?:gtk4|gtk|glib|gio|sourceview5)\s*::|\buse\s+(?:gtk4|gtk|glib|gio|sourceview5)\b|\bcrate::(?:views|transport)\b|\bcrate::\{[^}]*\b(?:views|transport)\b', path.read_text()):
        errors.append(f'layer boundary (presentation imports GTK, views or transport): {path.relative_to(root)}')
desktop_src = root/'crates/lade-desktop/src'
# App shortcuts come from DEFAULT_APP_KEYBINDINGS through the keymap; only the terminal reads raw keys,
# to forward them to the child process.
raw_keys = {desktop_src/'views/terminal.rs'}
for path in desktop_src.rglob('*.rs'):
    text = path.read_text()
    if path not in raw_keys and re.search(r'\bgdk::Key\b|\bKey::\w|\bEventControllerKey\b|\bconnect_key_(?:pressed|released)\b', text):
        errors.append(f'hardcoded key handling (add an AppAction to DEFAULT_APP_KEYBINDINGS): {path.relative_to(root)}')
    if re.search(r'\bShortcutTrigger::parse_string\(\s*"', text):
        errors.append(f'literal accelerator (add an AppAction to DEFAULT_APP_KEYBINDINGS): {path.relative_to(root)}')
for path in (root/'crates').glob('*/src/**/*.rs'):
    if path.with_suffix('').is_dir():
        errors.append(f'module root outside mod.rs (use {path.stem}/mod.rs): {path.relative_to(root)}')
worker_src = root/'packages/pi-worker/src'
worker_packages = {'@earendil-works/pi-coding-agent', 'undici'}
pi_ai = root/'packages/pi-worker/node_modules/@earendil-works/pi-ai/dist/index.js'
worker_builtins = {'node:console', 'node:crypto', 'node:events', 'node:fs', 'node:http', 'node:https', 'node:net', 'node:path', 'node:stream', 'node:timers/promises', 'node:tls'}
for path in worker_src.rglob('*.ts'):
    text = path.read_text()
    imports = re.findall(r'(?:from|import)\s+["\']([^"\']+)["\']', text)
    is_worker = path in (worker_src/'worker.ts', worker_src/'catalog.ts') or worker_src/'worker' in path.parents
    def reviewed(x):
        if x.startswith(('./', '../')):
            target = (path.parent/x).resolve()
            if path == worker_src/'worker/pi-ai.ts' and target == pi_ai:
                return True
            return worker_src in target.parents
        return x == 'node:crypto' or (is_worker and (x in worker_packages or x in worker_builtins))
    if not all(reviewed(x) for x in imports):
        errors.append(f'unreviewed worker dependency: {path.relative_to(root)}')
    if re.search(r'\b(?:require|eval|Function|import)\s*\(', text):
        errors.append(f'unreviewed runtime loader: {path.relative_to(root)}')
if errors:
    raise SystemExit('\n'.join(errors))
print(json.dumps(graph, sort_keys=True, indent=2))
