use super::models::{endpoint, variable};
use super::*;
use crate::support::random_fill;

fn temp(tag: &str) -> PathBuf {
    let mut bytes = [0u8; 8];
    random_fill(&mut bytes).unwrap();
    let dir = std::env::temp_dir().join(format!("lade-profile-{tag}-{}", hex(&bytes)));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn extension_hashes_match_the_worker_algorithm() {
    let dir = temp("hash");
    let ext = dir.join("ext");
    fs::create_dir_all(ext.join("lib")).unwrap();
    fs::write(ext.join("index.js"), "export default function () {}\n").unwrap();
    fs::write(ext.join("lib/util.js"), "export const x = 1;\n").unwrap();
    assert_eq!(
        extension_hash(&ext.join("index.js")).unwrap(),
        "4554c00dbb28cad89d67afb301d893073eefca19bee50292764c7b8c3dc8bf03"
    );
    assert_eq!(
        extension_hash(&ext).unwrap(),
        "3649d03b8d53b790fab2b926092c3e3ff4dfac57fbf968ab8c3e8e27b767d73a"
    );
    std::os::unix::fs::symlink("index.js", ext.join("link.js")).unwrap();
    assert!(extension_hash(&ext).unwrap_err().contains("symbolic link"));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn snapshots_contain_only_approved_unchanged_extensions() {
    let dir = temp("snapshot");
    let profile = dir.join("profile");
    fs::create_dir_all(profile.join("extensions")).unwrap();
    fs::create_dir_all(profile.join("skills/demo")).unwrap();
    fs::write(profile.join("AGENTS.md"), "context").unwrap();
    fs::write(profile.join("skills/demo/SKILL.md"), "skill").unwrap();
    fs::write(profile.join("extensions/a.js"), "a").unwrap();
    fs::write(profile.join("extensions/b.js"), "b").unwrap();
    fs::write(profile.join("extensions/notes.txt"), "ignored").unwrap();
    let a = sha256(b"a");
    let entries = scan(&profile);
    assert_eq!(
        entries.iter().filter(|e| e.kind == Kind::Extension).count(),
        2
    );
    let dest = dir.join("session/profile");
    let loaded = materialize(&profile, &dest, |name, sha| name == "a.js" && sha == a).unwrap();
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].name, "a.js");
    assert!(dest.join("AGENTS.md").is_file());
    assert!(dest.join("skills/demo/SKILL.md").is_file());
    assert!(
        !dest.join("extensions/b.js").exists(),
        "unapproved code is never copied"
    );
    fs::write(profile.join("extensions/a.js"), "changed").unwrap();
    let loaded = materialize(&profile, &dest, |name, sha| name == "a.js" && sha == a).unwrap();
    assert!(loaded.is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn variables_need_the_custom_prefix() {
    assert_eq!(variable("$LADE_PROVIDER_KEY"), Some("LADE_PROVIDER_KEY"));
    assert_eq!(variable("${LADE_PROVIDER_KEY}"), Some("LADE_PROVIDER_KEY"));
    assert_eq!(variable("$OPENAI_API_KEY"), None);
    assert_eq!(variable("$LADE_PROVIDER_key"), None);
    assert_eq!(variable("$LADE_PROVIDER_"), None);
}

#[test]
fn endpoints_parse_scheme_host_and_port() {
    assert_eq!(
        endpoint("https://api.example.com/v1").unwrap(),
        (true, "api.example.com".into(), 443)
    );
    assert_eq!(
        endpoint("http://localhost:11434/v1").unwrap(),
        (false, "localhost".into(), 11434)
    );
    assert_eq!(
        endpoint("http://[::1]:8080").unwrap(),
        (false, "::1".into(), 8080)
    );
    assert!(endpoint("ftp://x").is_err());
    assert!(endpoint("https://user@host").is_err());
    assert!(endpoint("https://host:0").is_err());
}

#[test]
fn custom_providers_follow_the_trust_rules() {
    let ok = br#"{"providers":{"local":{"baseUrl":"http://127.0.0.1:11434/v1","apiKey":"ollama","api":"openai-completions","models":[{"id":"m"}]},
        "proxy":{"baseUrl":"https://llm.example.com/v1","apiKey":"$LADE_PROVIDER_PROXY","headers":{"x-team":"lade"}}}}"#;
    let providers = custom_providers(ok).unwrap();
    assert_eq!(providers.len(), 2);
    assert!(providers[0].local);
    assert_eq!(providers[1].vars, ["LADE_PROVIDER_PROXY"]);
    assert_eq!(providers[1].port, 443);
    for (bad, why) in [
        (
            r#"{"providers":{"p":{"baseUrl":"https://h","apiKey":"!op read x"}}}"#,
            "shell",
        ),
        (
            r#"{"providers":{"p":{"baseUrl":"https://h","apiKey":"sk-literal"}}}"#,
            "credentials.env",
        ),
        (
            r#"{"providers":{"p":{"baseUrl":"https://h","apiKey":"$OPENAI_API_KEY"}}}"#,
            "variable",
        ),
        (
            r#"{"providers":{"p":{"baseUrl":"http://public.example"}}}"#,
            "plain HTTP",
        ),
        (
            r#"{"providers":{"anthropic":{"baseUrl":"https://proxy"}}}"#,
            "built-in",
        ),
        (
            r#"{"providers":{"p":{"baseUrl":"https://h","oauth":"radius"}}}"#,
            "OAuth",
        ),
        (
            r#"{"providers":{"p":{"baseUrl":"https://h","headers":{"k":"!cmd"}}}}"#,
            "shell",
        ),
    ] {
        let error = custom_providers(bad.as_bytes()).unwrap_err();
        assert!(error.contains(why), "{bad}: {error}");
    }
}

#[test]
fn per_model_headers_follow_the_provider_header_rules() {
    for place in [
        r#""models":[{"id":"ok"},{"id":"m","headers":{"k":"VALUE"}}]"#,
        r#""modelOverrides":{"m":{"headers":{"k":"VALUE"}}}"#,
        r#""imageModelOverrides":{"m":{"headers":{"k":"VALUE"}}}"#,
        r#""classifierModelOverrides":{"m":{"headers":{"k":"VALUE"}}}"#,
    ] {
        let parse = |value| {
            let provider = place.replace("VALUE", value);
            custom_providers(
                format!(r#"{{"providers":{{"p":{{"baseUrl":"https://h",{provider}}}}}}}"#)
                    .as_bytes(),
            )
        };
        assert!(parse("!cmd").unwrap_err().contains("shell"), "{place}");
        assert!(
            parse("$OPENAI_API_KEY").unwrap_err().contains("variable"),
            "{place}"
        );
        assert_eq!(
            parse("$LADE_PROVIDER_TEAM").unwrap()[0].vars,
            ["LADE_PROVIDER_TEAM"],
            "{place}"
        );
    }
}

#[test]
fn a_failed_import_entry_leaves_nothing_behind_and_uses_no_budget() {
    let dir = temp("import");
    let (source, profile) = (dir.join("pi"), dir.join("profile"));
    fs::create_dir_all(source.join("skills/big")).unwrap();
    fs::create_dir_all(source.join("skills/small")).unwrap();
    fs::write(source.join("skills/big/SKILL.md"), "big").unwrap();
    let blob = fs::File::create(source.join("skills/big/blob")).unwrap();
    blob.set_len(MAX_COPY_BYTES).unwrap();
    fs::write(source.join("skills/small/SKILL.md"), "small").unwrap();

    let report = import(&source, &profile).unwrap();
    assert_eq!(report.copied, ["skills/small"]);
    assert_eq!(report.skipped, ["skills/big: profile too large"]);
    assert!(!profile.join("skills/big").exists());

    blob.set_len(1).unwrap();
    let report = import(&source, &profile).unwrap();
    assert_eq!(report.copied, ["skills/big"]);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_import_skips_too_deep_entries_and_names_what_it_left_out_of_the_others() {
    let dir = temp("import-whole");
    let (source, profile) = (dir.join("pi"), dir.join("profile"));
    let nested = |levels: usize| (0..levels).fold(PathBuf::new(), |path, _| path.join("d"));
    for (name, levels) in [("deepest", MAX_DEPTH), ("too-deep", MAX_DEPTH + 1)] {
        let last = source.join("skills").join(name).join(nested(levels));
        fs::create_dir_all(&last).unwrap();
        fs::write(last.join("file"), "x").unwrap();
    }
    let bin = source.join("extensions/tool/node_modules/.bin");
    fs::create_dir_all(&bin).unwrap();
    fs::write(source.join("extensions/tool/index.js"), "x").unwrap();
    std::os::unix::fs::symlink("../a/cli.js", bin.join("a")).unwrap();
    std::os::unix::fs::symlink("../b/cli.js", bin.join("b")).unwrap();

    let report = import(&source, &profile).unwrap();
    assert_eq!(report.copied, ["skills/deepest", "extensions/tool"]);
    assert_eq!(
        report.skipped,
        [
            "skills/too-deep: nested too deeply",
            "extensions/tool: copied without 2 symbolic links or special files, \
             such as node_modules/.bin/a",
        ]
    );
    assert!(!profile.join("skills/too-deep").exists());

    let snapshot = dir.join("snapshot");
    materialize(&profile, &snapshot, |_, _| false).unwrap();
    let last = Path::new("skills/deepest").join(nested(MAX_DEPTH));
    assert!(
        snapshot.join(last).join("file").is_file(),
        "an imported skill reaches the session whole"
    );
    fs::remove_dir_all(&dir).unwrap();
}
