

Environment notes: the pinned Rust toolchain is installed in `.tools/` (use `./scripts/cargo`) and the worker's npm
dependencies are installed. In this container two tests fail for environment reasons (no unprivileged user
namespaces): `adapters_sandbox::process_limit_is_enforced_inside_the_sandbox_and_cannot_be_raised` and
`supervision_terminal::prompt_names_lade_and_the_terminal_mode`. Ignore those two failures. Do not push or open pull
requests.
