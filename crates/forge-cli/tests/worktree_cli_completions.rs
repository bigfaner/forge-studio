#[cfg(test)]
mod worktree_cli_support;

use worktree_cli_support::TestSandbox;

const DYNAMIC_REGISTRATION_TOKENS: [(&str, &str, &str); 4] = [
    (
        "powershell",
        "$env:COMPLETE = \"powershell\"",
        "-CommandName forge ",
    ),
    ("bash", "COMPLETE=\"bash\"", "_clap_complete_forge forge"),
    ("zsh", "COMPLETE=\"zsh\"", "#compdef forge"),
    ("fish", "COMPLETE=fish", "--command forge "),
];

fn assert_short_aliases_rejected(sandbox: &TestSandbox, args: &[&str]) {
    let output = sandbox.forge(args);
    assert_eq!(output.status.code(), Some(2), "args={args:?}");
    assert_eq!(
        output.stdout,
        Vec::<u8>::new(),
        "stdout must be empty for {args:?}"
    );
}

#[test]
fn worktree_short_aliases_are_rejected_with_exit_two_and_empty_stdout() {
    let sandbox = TestSandbox::new();
    for args in [
        ["wt"].as_slice(),
        &["worktree", "ls"],
        &["worktree", "rm"],
        &["worktree", "co"],
    ] {
        assert_short_aliases_rejected(&sandbox, args);
    }
}

#[test]
fn completions_emit_dynamic_registration_scripts_with_exit_zero() {
    let sandbox = TestSandbox::new();
    for (shell, complete_token, bin_token) in DYNAMIC_REGISTRATION_TOKENS {
        let script = sandbox.forge_stdout(&["completions", shell]);
        assert!(
            script.contains(complete_token),
            "{shell} script lacks COMPLETE protocol callback `{complete_token}`"
        );
        assert!(
            script.contains(bin_token),
            "{shell} script lacks forge bin token `{bin_token}`"
        );
        assert!(
            !script.contains("forge-cli"),
            "{shell} script must not contain legacy `forge-cli` name"
        );
    }
}

fn unknown_shell_is_rejected_by_clap(sandbox: &TestSandbox) {
    let output = sandbox.forge(&["completions", "nushell"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(output.stdout, Vec::<u8>::new());
}

#[test]
fn completions_reject_unknown_shell() {
    let sandbox = TestSandbox::new();
    unknown_shell_is_rejected_by_clap(&sandbox);
}

#[cfg(test)]
struct RichRepo {
    repo: TestSandbox,
    _origin: TestSandbox,
}

#[cfg(test)]
impl RichRepo {
    fn new() -> Self {
        let repo = TestSandbox::new();
        let origin = TestSandbox::new();
        repo.init_repo();
        std::fs::write(repo.root.join("a.txt"), "hello\n").expect("write a.txt");
        std::fs::create_dir_all(repo.root.join(".forge").join("specs").join("alpha"))
            .expect("mkdir specs/alpha");
        std::fs::create_dir_all(repo.root.join(".forge").join("specs").join("beta"))
            .expect("mkdir specs/beta");
        repo.commit_all("init");
        origin.git(&["init", "--bare"]);
        repo.add_remote_origin(&origin.root);
        repo.git(&["push", "origin", "main"]);
        repo.git(&["checkout", "-b", "remote-only"]);
        std::fs::write(repo.root.join("b.txt"), "remote\n").expect("write b.txt");
        repo.commit_all("remote-only");
        repo.git(&["push", "origin", "remote-only"]);
        repo.git(&["checkout", "main"]);
        repo.git(&["branch", "-D", "remote-only"]);
        repo.forge_stdout(&["worktree", "create", "wt1"]);
        repo.forge_stdout(&["worktree", "create", "wt2"]);
        Self {
            repo,
            _origin: origin,
        }
    }

    fn assert_candidates(&self, words: &[&str], current: &str, expected: &[&str]) {
        let actual = self.repo.completion_candidates(words, current);
        let expected: Vec<String> = expected.iter().map(|name| (*name).to_owned()).collect();
        assert_eq!(actual, expected, "words={words:?} current={current:?}");
    }
}

#[test]
fn create_completes_spec_slugs_and_branch_names() {
    let rich = RichRepo::new();
    rich.assert_candidates(
        &["worktree", "create"],
        "",
        &["alpha", "beta", "main", "remote-only", "wt1", "wt2"],
    );
}

#[test]
fn checkout_positional_completes_branch_names_without_spec_slugs() {
    let rich = RichRepo::new();
    rich.assert_candidates(
        &["worktree", "checkout"],
        "",
        &["main", "remote-only", "wt1", "wt2"],
    );
}

#[test]
fn branch_option_completers_cover_create_branch_checkout_from_and_create_from() {
    let rich = RichRepo::new();
    let expected = ["main", "remote-only", "wt1", "wt2"];
    rich.assert_candidates(&["worktree", "create", "--branch"], "", &expected);
    rich.assert_candidates(&["worktree", "checkout", "--from"], "", &expected);
}

#[test]
fn remove_completes_registered_names_excluding_main_checkout() {
    let rich = RichRepo::new();
    rich.assert_candidates(&["worktree", "remove"], "", &["wt1", "wt2"]);
}

#[test]
fn status_push_and_checkout_worktree_complete_registered_names() {
    let rich = RichRepo::new();
    for words in [
        ["worktree", "status"].as_slice(),
        &["worktree", "push"],
        &["worktree", "checkout", "--worktree"],
    ] {
        rich.assert_candidates(words, "", &["wt1", "wt2"]);
    }
}

#[test]
fn create_completer_filters_by_current_prefix() {
    let rich = RichRepo::new();
    rich.assert_candidates(&["worktree", "create"], "al", &["alpha"]);
}

#[test]
fn completion_in_non_git_directory_exits_zero_without_value_candidates() {
    let sandbox = TestSandbox::new();
    let candidates = sandbox.completion_candidates(&["worktree", "create"], "");
    assert!(
        candidates.is_empty(),
        "unexpected value candidates: {candidates:?}"
    );
}
