mod common;

use std::path::Path;
use std::process::Command;

use common::{configure_peer, configure_user, git, git_ok};
use figit::backend::{
    self, ConflictSide, DiffLineSelection, DiffTarget, RebaseAction, RebaseOutcome,
};
use figit::core::model::GitPath;
use tempfile::TempDir;

fn repository() -> (TempDir, String, String) {
    let temp = tempfile::tempdir().expect("create repository directory");
    let path = temp.path();
    git_ok(path, &["init", "--quiet", "--initial-branch=main"]);
    configure_user(path);

    std::fs::write(path.join("file.txt"), "root\n").unwrap();
    git_ok(path, &["add", "file.txt"]);
    git_ok(path, &["commit", "--quiet", "-m", "root commit"]);

    std::fs::write(path.join("file.txt"), "target\n").unwrap();
    git_ok(path, &["commit", "--quiet", "-am", "target commit"]);
    let target = git_ok(path, &["rev-parse", "HEAD"]);

    std::fs::write(path.join("file.txt"), "tip\n").unwrap();
    git_ok(path, &["commit", "--quiet", "-am", "tip commit"]);
    let tip = git_ok(path, &["rev-parse", "HEAD"]);

    (temp, target, tip)
}

fn merge_repository() -> (TempDir, String) {
    let temp = tempfile::tempdir().expect("create merge repository directory");
    let path = temp.path();
    git_ok(path, &["init", "--quiet", "--initial-branch=main"]);
    configure_user(path);

    std::fs::write(path.join("root.txt"), "root\n").unwrap();
    git_ok(path, &["add", "root.txt"]);
    git_ok(path, &["commit", "--quiet", "-m", "root commit"]);

    git_ok(path, &["checkout", "--quiet", "-b", "side"]);
    std::fs::write(path.join("side.txt"), "side\n").unwrap();
    git_ok(path, &["add", "side.txt"]);
    git_ok(path, &["commit", "--quiet", "-m", "side commit"]);

    git_ok(path, &["checkout", "--quiet", "main"]);
    std::fs::write(path.join("main.txt"), "main\n").unwrap();
    git_ok(path, &["add", "main.txt"]);
    git_ok(path, &["commit", "--quiet", "-m", "main commit"]);
    git_ok(
        path,
        &["merge", "--quiet", "--no-ff", "-m", "merge target", "side"],
    );
    let target = git_ok(path, &["rev-parse", "HEAD"]);

    std::fs::write(path.join("tip.txt"), "tip\n").unwrap();
    git_ok(path, &["add", "tip.txt"]);
    git_ok(path, &["commit", "--quiet", "-m", "tip commit"]);

    (temp, target)
}

fn tui_fixture_repository() -> TempDir {
    let temp = tempfile::tempdir().expect("create TUI fixture clone");
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/tui-e2e.sh");
    let status = Command::new("bash")
        .arg(fixture)
        .arg(temp.path())
        .status()
        .expect("run TUI fixture builder");
    assert!(status.success(), "TUI fixture builder failed");
    git_ok(temp.path(), &["reset", "--hard", "HEAD"]);
    git_ok(temp.path(), &["clean", "-f", "--", "z-discard.txt"]);
    temp
}

fn fixture_commit(path: &Path, subject: &str) -> String {
    git_ok(
        path,
        &[
            "log",
            "--all",
            "--format=%H",
            "--fixed-strings",
            "--grep",
            subject,
        ],
    )
}

fn conflicted_repository() -> TempDir {
    let temp = tempfile::tempdir().expect("create conflict repository");
    let path = temp.path();
    git_ok(path, &["init", "--quiet", "--initial-branch=main"]);
    configure_user(path);
    std::fs::write(path.join("file.txt"), "base\n").unwrap();
    git_ok(path, &["add", "file.txt"]);
    git_ok(path, &["commit", "--quiet", "-m", "base"]);

    git_ok(path, &["checkout", "--quiet", "-b", "feature"]);
    std::fs::write(path.join("file.txt"), "theirs\n").unwrap();
    git_ok(path, &["commit", "--quiet", "-am", "theirs"]);

    git_ok(path, &["checkout", "--quiet", "main"]);
    std::fs::write(path.join("file.txt"), "ours\n").unwrap();
    git_ok(path, &["commit", "--quiet", "-am", "ours"]);
    let merge = git(path, &["merge", "--no-ff", "-m", "conflict", "feature"]);
    assert!(!merge.status.success(), "fixture merge should conflict");
    temp
}

#[test]
fn reword_replays_target_and_descendants_with_new_message() {
    let (temp, target, old_tip) = repository();
    let backend = backend::open(temp.path()).expect("open repository");

    let outcome = backend
        .rebase_commit(
            &target,
            &RebaseAction::Reword {
                title: "new target title".into(),
                description: "new target body".into(),
            },
        )
        .expect("reword commit");

    assert_eq!(outcome, RebaseOutcome::Completed);
    let new_tip = git_ok(temp.path(), &["rev-parse", "HEAD"]);
    assert_ne!(new_tip, old_tip);
    assert_eq!(
        git_ok(temp.path(), &["show", "-s", "--format=%B", &target]),
        "target commit"
    );
    let rewritten_message = git_ok(temp.path(), &["show", "-s", "--format=%B", "HEAD~1"]);
    assert_eq!(rewritten_message, "new target title\n\nnew target body");
    assert_eq!(
        git_ok(temp.path(), &["log", "--format=%s", "-3"]),
        "tip commit\nnew target title\nroot commit"
    );
}

#[test]
fn interactive_plan_rewords_and_preserves_the_rest_of_the_todo() {
    let (temp, target, _) = repository();
    let backend = backend::open(temp.path()).expect("open repository");
    let mut plan = backend
        .prepare_rebase_plan(&target)
        .expect("build todo plan");

    let target_entry = plan
        .blocks
        .iter_mut()
        .find_map(|block| match block {
            figit::backend::RebasePlanBlock::Commits(entries) => {
                entries.iter_mut().find(|entry| entry.id == target)
            }
            _ => None,
        })
        .expect("selected commit in todo");
    target_entry.action = figit::backend::RebaseTodoAction::Reword;
    target_entry.title = "planned title".into();
    target_entry.description = "planned body".into();

    let outcome = backend
        .execute_rebase_plan(&plan)
        .expect("execute todo plan");

    assert_eq!(outcome, RebaseOutcome::Completed);
    assert_eq!(
        git_ok(temp.path(), &["log", "--format=%s", "-3"]),
        "tip commit\nplanned title\nroot commit"
    );
    assert_eq!(
        git_ok(temp.path(), &["show", "-s", "--format=%B", "HEAD~1"]),
        "planned title\n\nplanned body"
    );
}

#[test]
fn interactive_plan_reorders_commits_inside_a_linear_sequence() {
    let temp = tempfile::tempdir().expect("create repository");
    let path = temp.path();
    git_ok(path, &["init", "--quiet", "--initial-branch=main"]);
    configure_user(path);
    std::fs::write(path.join("root.txt"), "root\n").unwrap();
    git_ok(path, &["add", "root.txt"]);
    git_ok(path, &["commit", "--quiet", "-m", "root commit"]);
    std::fs::write(path.join("one.txt"), "one\n").unwrap();
    git_ok(path, &["add", "one.txt"]);
    git_ok(
        path,
        &["commit", "--quiet", "-m", "first independent commit"],
    );
    let first = git_ok(path, &["rev-parse", "HEAD"]);
    std::fs::write(path.join("two.txt"), "two\n").unwrap();
    git_ok(path, &["add", "two.txt"]);
    git_ok(
        path,
        &["commit", "--quiet", "-m", "second independent commit"],
    );
    let backend = backend::open(path).expect("open repository");
    let mut plan = backend
        .prepare_rebase_plan(&first)
        .expect("build todo plan");
    let block = plan
        .blocks
        .iter_mut()
        .find_map(|block| match block {
            figit::backend::RebasePlanBlock::Commits(entries) if entries.len() == 2 => {
                Some(entries)
            }
            _ => None,
        })
        .expect("two commits in one reorderable sequence");
    block.swap(0, 1);

    backend
        .execute_rebase_plan(&plan)
        .expect("execute reordered plan");

    assert_eq!(
        git_ok(path, &["log", "--format=%s", "-3"]),
        "first independent commit\nsecond independent commit\nroot commit"
    );
    assert_eq!(
        std::fs::read_to_string(path.join("one.txt")).unwrap(),
        "one\n"
    );
    assert_eq!(
        std::fs::read_to_string(path.join("two.txt")).unwrap(),
        "two\n"
    );
}

#[test]
fn interactive_plan_supports_squash_fixup_and_drop_actions() {
    for action in [
        figit::backend::RebaseTodoAction::Squash,
        figit::backend::RebaseTodoAction::Fixup,
        figit::backend::RebaseTodoAction::Drop,
    ] {
        let (temp, target, tip) = repository();
        let backend = backend::open(temp.path()).expect("open repository");
        let mut plan = backend
            .prepare_rebase_plan(&target)
            .expect("build todo plan");
        let entry = plan
            .blocks
            .iter_mut()
            .find_map(|block| match block {
                figit::backend::RebasePlanBlock::Commits(entries) => {
                    entries.iter_mut().find(|entry| entry.id == tip)
                }
                _ => None,
            })
            .expect("tip commit in todo");
        entry.action = action.clone();

        backend
            .execute_rebase_plan(&plan)
            .expect("execute commit action");

        assert_eq!(git_ok(temp.path(), &["rev-list", "--count", "HEAD"]), "2");
        assert_eq!(
            std::fs::read_to_string(temp.path().join("file.txt")).unwrap(),
            if action == figit::backend::RebaseTodoAction::Drop {
                "target\n"
            } else {
                "tip\n"
            }
        );
        if action == figit::backend::RebaseTodoAction::Fixup {
            assert_eq!(
                git_ok(temp.path(), &["show", "-s", "--format=%s", "HEAD"]),
                "target commit"
            );
        }
        if action == figit::backend::RebaseTodoAction::Drop {
            assert_eq!(
                git_ok(temp.path(), &["show", "-s", "--format=%s", "HEAD"]),
                "target commit"
            );
        }
    }
}

#[test]
fn planned_reword_survives_an_earlier_edit_pause() {
    let (temp, target, tip) = repository();
    let backend = backend::open(temp.path()).expect("open repository");
    let mut plan = backend
        .prepare_rebase_plan(&target)
        .expect("build todo plan");
    let entries = plan
        .blocks
        .iter_mut()
        .find_map(|block| match block {
            figit::backend::RebasePlanBlock::Commits(entries) if entries.len() == 2 => {
                Some(entries)
            }
            _ => None,
        })
        .expect("two commits in todo");
    entries[0].action = figit::backend::RebaseTodoAction::Edit;
    entries[1].action = figit::backend::RebaseTodoAction::Reword;
    entries[1].title = "planned tip".into();
    entries[1].description = "message saved across edit".into();

    let RebaseOutcome::StoppedAtCommit {
        target: stopped,
        parents,
        title,
        description,
    } = backend
        .execute_rebase_plan(&plan)
        .expect("start planned rebase")
    else {
        panic!("first planned action is edit");
    };
    backend
        .finish_rebase_edit(&stopped, &parents, &title, &description)
        .expect("finish first edit");
    assert_eq!(
        backend
            .continue_rebase()
            .expect("continue to planned reword"),
        RebaseOutcome::Completed
    );

    assert_eq!(
        git_ok(temp.path(), &["show", "-s", "--format=%B", "HEAD"]),
        "planned tip\n\nmessage saved across edit"
    );
    assert_ne!(git_ok(temp.path(), &["rev-parse", "HEAD"]), tip);
}

#[test]
fn reword_message_editor_does_not_consume_a_later_squash_editor() {
    let (temp, target, tip) = repository();
    let backend = backend::open(temp.path()).expect("open repository");
    let mut plan = backend
        .prepare_rebase_plan(&target)
        .expect("build todo plan");
    let entries = plan
        .blocks
        .iter_mut()
        .find_map(|block| match block {
            figit::backend::RebasePlanBlock::Commits(entries) if entries.len() == 2 => {
                Some(entries)
            }
            _ => None,
        })
        .expect("two commits in todo");
    entries[0].action = figit::backend::RebaseTodoAction::Reword;
    entries[0].title = "planned target".into();
    entries[1].action = figit::backend::RebaseTodoAction::Squash;

    backend
        .execute_rebase_plan(&plan)
        .expect("execute mixed reword/squash plan");

    assert_eq!(git_ok(temp.path(), &["rev-list", "--count", "HEAD"]), "2");
    assert_eq!(
        git_ok(temp.path(), &["show", "-s", "--format=%s", "HEAD"]),
        "planned target"
    );
    assert_ne!(git_ok(temp.path(), &["rev-parse", "HEAD"]), tip);
}

#[test]
fn fixture_rebase_plan_can_swap_the_commandline_and_multi_file_commits() {
    let temp = tui_fixture_repository();

    let first = fixture_commit(temp.path(), "ullamco laboris");
    let multi_file = fixture_commit(temp.path(), "nisi ut aliquip");
    let backend = backend::open(temp.path()).expect("open fixture repository");
    let mut plan = backend
        .prepare_rebase_plan(&first)
        .expect("build fixture rebase plan");
    let sequence = plan
        .blocks
        .iter_mut()
        .find_map(|block| match block {
            figit::backend::RebasePlanBlock::Commits(entries)
                if entries.iter().any(|entry| entry.id == first)
                    && entries.iter().any(|entry| entry.id == multi_file) =>
            {
                Some(entries)
            }
            _ => None,
        })
        .expect("both mainline commits share a reorderable sequence");
    let first_index = sequence.iter().position(|entry| entry.id == first).unwrap();
    let multi_index = sequence
        .iter()
        .position(|entry| entry.id == multi_file)
        .unwrap();
    assert_eq!(
        multi_index,
        first_index + 1,
        "fixture commits should be adjacent"
    );
    sequence.swap(first_index, multi_index);

    backend
        .execute_rebase_plan(&plan)
        .expect("reorder fixture commits");

    assert_eq!(
        git_ok(temp.path(), &["log", "--first-parent", "--format=%s", "-8"]),
        "merge esse cillum\nvoluptate velit\nin reprehenderit\nduis aute irure\nex ea commodo\nullamco laboris\nnisi ut aliquip\nmerge magna aliqua"
    );
    assert_eq!(
        git_ok(temp.path(), &["show", "--format=", "--name-only", "HEAD~5"]),
        "cli.txt"
    );
    assert_eq!(
        git_ok(temp.path(), &["show", "--format=", "--name-only", "HEAD~6"]),
        "CHANGELOG.md\ndeploy.txt\nsrc/deploy.rs\nsrc/main.rs\nsrc/rollout.rs"
    );
}

#[test]
fn reordered_consecutive_same_file_commits_can_be_resolved() {
    let temp = tui_fixture_repository();
    let path = temp.path();
    let ready = fixture_commit(path, "ex ea commodo");
    let blocked = fixture_commit(path, "duis aute irure");
    let backend = backend::open(path).expect("open fixture repository");
    let mut plan = backend
        .prepare_rebase_plan(&ready)
        .expect("prepare conflicting plan");
    let sequence = plan
        .blocks
        .iter_mut()
        .find_map(|block| match block {
            figit::backend::RebasePlanBlock::Commits(entries)
                if entries.iter().any(|entry| entry.id == ready)
                    && entries.iter().any(|entry| entry.id == blocked) =>
            {
                Some(entries)
            }
            _ => None,
        })
        .expect("same-file commits share a sequence");
    let ready_index = sequence.iter().position(|entry| entry.id == ready).unwrap();
    let blocked_index = sequence
        .iter()
        .position(|entry| entry.id == blocked)
        .unwrap();
    sequence.swap(ready_index, blocked_index);

    assert!(
        backend
            .execute_rebase_plan(&plan)
            .unwrap_err()
            .to_string()
            .contains("could not apply"),
        "the reordered patch should conflict because it depends on the previous file contents"
    );
    assert!(backend.rebase_in_progress().unwrap());
    let conflicts = backend
        .status()
        .unwrap()
        .into_iter()
        .filter(|entry| entry.is_conflict())
        .map(|entry| entry.path)
        .collect::<Vec<_>>();
    assert!(conflicts.contains(&GitPath::from("src/deploy.rs")));
    assert!(!conflicts.contains(&GitPath::from("src/main.rs")));
    let versions = backend
        .conflict_versions(&GitPath::from("src/deploy.rs"))
        .unwrap()
        .unwrap();
    assert!(String::from_utf8_lossy(versions.base.as_deref().unwrap()).contains("Preview"));
    assert!(String::from_utf8_lossy(versions.ours.as_deref().unwrap())
        .contains("== DeployStatus::Ready"));
    assert!(String::from_utf8_lossy(versions.theirs.as_deref().unwrap()).contains("approved"));
    let commits = backend.conflict_commits().unwrap().unwrap();
    assert_eq!(commits.ours, git_ok(path, &["rev-parse", "HEAD"]));
    assert_eq!(commits.theirs, blocked);
    assert_eq!(
        commits.base,
        Some(git_ok(path, &["merge-base", "HEAD", "REBASE_HEAD"]))
    );
    let conflict_diff = backend
        .diff(
            &GitPath::from("src/deploy.rs"),
            figit::backend::DiffTarget::Worktree,
        )
        .expect("read deploy conflict diff");
    assert!(conflict_diff.contains("ours (current base)"));
    assert!(conflict_diff.contains("theirs (incoming commit)"));
    assert!(conflict_diff.contains("Preview"));
    assert!(conflict_diff.contains("approved"));

    // Pick the incoming approval-aware implementation. The earlier preview
    // commit then conflicts against it; keep the approval-aware result so the
    // final source and call site remain consistent.
    backend
        .resolve_conflict(&GitPath::from("src/deploy.rs"), ConflictSide::Theirs)
        .unwrap();
    assert!(backend.continue_rebase().is_err());
    assert!(backend
        .status()
        .unwrap()
        .iter()
        .any(|entry| entry.path == "src/deploy.rs" && entry.is_conflict()));
    backend
        .resolve_conflict(&GitPath::from("src/deploy.rs"), ConflictSide::Ours)
        .unwrap();
    assert_eq!(backend.continue_rebase().unwrap(), RebaseOutcome::Completed);
    let deploy_source = std::fs::read_to_string(path.join("src/deploy.rs")).unwrap();
    assert!(deploy_source.contains("DeployStatus::Preview"));
    assert!(deploy_source.contains("approved"));
    assert!(std::fs::read_to_string(path.join("src/main.rs"))
        .unwrap()
        .contains("can_deploy(status, approved)"));
}

#[test]
fn reordered_rollout_policy_commits_conflict_in_source() {
    let temp = tui_fixture_repository();
    let path = temp.path();
    let percentages = fixture_commit(path, "in reprehenderit");
    let health_window = fixture_commit(path, "voluptate velit");
    let backend = backend::open(path).expect("open fixture repository");
    let mut plan = backend
        .prepare_rebase_plan(&percentages)
        .expect("prepare rollout policy plan");
    let sequence = plan
        .blocks
        .iter_mut()
        .find_map(|block| match block {
            figit::backend::RebasePlanBlock::Commits(entries)
                if entries.iter().any(|entry| entry.id == percentages)
                    && entries.iter().any(|entry| entry.id == health_window) =>
            {
                Some(entries)
            }
            _ => None,
        })
        .expect("rollout policy commits share a reorderable sequence");
    let percentages_index = sequence
        .iter()
        .position(|entry| entry.id == percentages)
        .unwrap();
    let health_window_index = sequence
        .iter()
        .position(|entry| entry.id == health_window)
        .unwrap();
    sequence.swap(percentages_index, health_window_index);

    assert!(backend
        .execute_rebase_plan(&plan)
        .unwrap_err()
        .to_string()
        .contains("could not apply"));
    let conflicts = backend
        .status()
        .unwrap()
        .into_iter()
        .filter(|entry| entry.is_conflict())
        .map(|entry| entry.path)
        .collect::<Vec<_>>();
    assert!(
        conflicts.contains(&GitPath::from("src/rollout.rs")),
        "reordering the policy edits should conflict in rollout.rs: {conflicts:?}"
    );
    assert!(
        conflicts.contains(&GitPath::from("src/main.rs")),
        "the reordered policy also changes its call site: {conflicts:?}"
    );
    let versions = backend
        .conflict_versions(&GitPath::from("src/rollout.rs"))
        .unwrap()
        .unwrap();
    assert!(String::from_utf8_lossy(versions.ours.as_deref().unwrap())
        .contains("max_unavailable: usize"));
    assert!(String::from_utf8_lossy(versions.theirs.as_deref().unwrap())
        .contains("minimum_healthy_seconds"));
    backend.abort_rebase().expect("abort conflict test rebase");
}

#[test]
fn interactive_plan_keeps_merge_rows_fixed_and_preserves_topology() {
    let (temp, merge) = merge_repository();
    let backend = backend::open(temp.path()).expect("open repository");
    let plan = backend
        .prepare_rebase_plan(&merge)
        .expect("prepare merge todo");
    assert!(plan.blocks.iter().any(|block| {
        matches!(block, figit::backend::RebasePlanBlock::Merge(entry) if entry.id == merge)
    }));

    assert_eq!(
        backend
            .execute_rebase_plan(&plan)
            .expect("execute merge-preserving plan"),
        RebaseOutcome::Completed
    );
    let rewritten_merge = git_ok(temp.path(), &["rev-list", "--parents", "-n", "1", "HEAD~1"]);
    assert_eq!(rewritten_merge.split_whitespace().count(), 3);
    assert_eq!(
        git_ok(temp.path(), &["log", "--format=%s", "-2"]),
        "tip commit\nmerge target"
    );
}

#[test]
fn edit_stops_rebase_at_selected_commit() {
    let (temp, target, _) = repository();
    let backend = backend::open(temp.path()).expect("open repository");

    let outcome = backend
        .rebase_commit(&target, &RebaseAction::Edit)
        .expect("start edit rebase");

    let RebaseOutcome::StoppedAtCommit { parents, .. } = outcome else {
        panic!("edit action should stop at the selected commit");
    };
    assert_eq!(
        git_ok(temp.path(), &["show", "-s", "--format=%s", "HEAD"]),
        "root commit"
    );
    let state_path = git_ok(temp.path(), &["rev-parse", "--git-path", "rebase-merge"]);
    assert!(
        temp.path().join(state_path).exists(),
        "edit should leave Git's rebase state active"
    );
    assert!(
        !git(temp.path(), &["diff", "--cached", "--quiet"])
            .status
            .success(),
        "the edited commit's changes should be staged"
    );
    std::fs::write(temp.path().join("edit.txt"), "added during edit\n").unwrap();
    git_ok(temp.path(), &["add", "edit.txt"]);
    backend
        .finish_rebase_edit(&target, &parents, "target commit", "")
        .expect("create replacement commit from staged edit");
    assert_eq!(
        backend.continue_rebase().expect("continue edited rebase"),
        RebaseOutcome::Completed
    );
    assert_eq!(
        git_ok(temp.path(), &["log", "--format=%s", "-3"]),
        "tip commit\ntarget commit\nroot commit"
    );
    assert_eq!(
        std::fs::read_to_string(temp.path().join("edit.txt")).unwrap(),
        "added during edit\n"
    );
}

#[test]
fn reword_supports_root_commit() {
    let (temp, _, _) = repository();
    let root = git_ok(temp.path(), &["rev-list", "--max-parents=0", "HEAD"]);
    let backend = backend::open(temp.path()).expect("open repository");

    let outcome = backend
        .rebase_commit(
            &root,
            &RebaseAction::Reword {
                title: "renamed root".into(),
                description: String::new(),
            },
        )
        .expect("reword root commit");

    assert_eq!(outcome, RebaseOutcome::Completed);
    assert_eq!(
        git_ok(temp.path(), &["log", "--format=%s", "-3"]),
        "tip commit\ntarget commit\nrenamed root"
    );
}

#[test]
fn reword_recreates_merge_commit_and_its_topology() {
    let (temp, target) = merge_repository();
    let backend = backend::open(temp.path()).expect("open repository");

    let outcome = backend
        .rebase_commit(
            &target,
            &RebaseAction::Reword {
                title: "renamed merge".into(),
                description: String::new(),
            },
        )
        .expect("reword merge commit");

    assert_eq!(outcome, RebaseOutcome::Completed);
    assert_eq!(
        git_ok(temp.path(), &["show", "-s", "--format=%s", "HEAD~1"]),
        "renamed merge"
    );
    let rewritten_merge = git_ok(temp.path(), &["rev-list", "--parents", "-n", "1", "HEAD~1"]);
    assert_eq!(
        rewritten_merge.split_whitespace().count(),
        3,
        "merge topology should be preserved"
    );
}

#[test]
fn edit_can_stop_at_a_merge_commit() {
    let (temp, target) = merge_repository();
    let backend = backend::open(temp.path()).expect("open repository");

    let outcome = backend
        .rebase_commit(&target, &RebaseAction::Edit)
        .expect("edit merge commit");

    let RebaseOutcome::StoppedAtCommit { parents, .. } = outcome else {
        panic!("edit action should stop at the selected merge commit");
    };
    assert_eq!(
        parents.len(),
        2,
        "edit state should retain both merge parents"
    );
    assert!(!git(temp.path(), &["diff", "--cached", "--quiet"])
        .status
        .success());
    std::fs::write(temp.path().join("edit.txt"), "merge edit\n").unwrap();
    git_ok(temp.path(), &["add", "edit.txt"]);
    backend
        .finish_rebase_edit(&target, &parents, "merge target", "")
        .expect("create replacement merge commit");
    assert_eq!(
        backend
            .continue_rebase()
            .expect("continue after merge edit"),
        RebaseOutcome::Completed
    );
    let rewritten_merge = git_ok(temp.path(), &["rev-list", "--parents", "-n", "1", "HEAD~1"]);
    assert_eq!(
        rewritten_merge.split_whitespace().count(),
        3,
        "merge topology should be retained"
    );
    assert_eq!(
        std::fs::read_to_string(temp.path().join("edit.txt")).unwrap(),
        "merge edit\n"
    );
}

#[test]
fn abort_rebase_restores_original_head_and_worktree() {
    let (temp, target, original_head) = repository();
    let backend = backend::open(temp.path()).expect("open repository");
    backend
        .rebase_commit(&target, &RebaseAction::Edit)
        .expect("stop for edit");

    assert!(backend.rebase_in_progress().expect("check rebase state"));
    backend.abort_rebase().expect("abort rebase");

    assert!(!backend
        .rebase_in_progress()
        .expect("check cleared rebase state"));
    assert_eq!(git_ok(temp.path(), &["rev-parse", "HEAD"]), original_head);
    assert!(git_ok(temp.path(), &["status", "--porcelain"]).is_empty());
}

#[test]
fn rebase_rewrite_refuses_dirty_worktree() {
    let (temp, target, _) = repository();
    std::fs::write(temp.path().join("uncommitted.txt"), "keep me\n").unwrap();
    let backend = backend::open(temp.path()).expect("open repository");

    let error = backend
        .rebase_commit(
            &target,
            &RebaseAction::Reword {
                title: "new title".into(),
                description: String::new(),
            },
        )
        .expect_err("dirty worktree must be protected");

    assert!(error.to_string().contains("commit or stash"));
    assert!(temp.path().join("uncommitted.txt").exists());
}

#[test]
fn conflict_side_choice_stages_the_resolution() {
    for (side, expected) in [
        (ConflictSide::Base, "base\n"),
        (ConflictSide::Ours, "ours\n"),
        (ConflictSide::Theirs, "theirs\n"),
    ] {
        let temp = conflicted_repository();
        let backend = backend::open(temp.path()).expect("open repository");
        let conflicts = backend.status().expect("read conflict status");
        assert_eq!(conflicts.len(), 1);
        assert!(conflicts[0].is_conflict());
        let versions = backend
            .conflict_versions(&GitPath::from("file.txt"))
            .unwrap()
            .unwrap();
        assert_eq!(versions.base.as_deref(), Some(b"base\n".as_slice()));
        assert_eq!(versions.ours.as_deref(), Some(b"ours\n".as_slice()));
        assert_eq!(versions.theirs.as_deref(), Some(b"theirs\n".as_slice()));
        let conflict_diff = backend
            .diff(
                &GitPath::from("file.txt"),
                figit::backend::DiffTarget::Worktree,
            )
            .expect("read conflict diff");
        assert!(
            conflict_diff.contains("ours = current base"),
            "{conflict_diff}"
        );
        assert!(conflict_diff.contains("theirs = incoming commit"));
        assert!(conflict_diff.contains("Working file with conflict markers"));

        backend
            .resolve_conflict(&GitPath::from("file.txt"), side)
            .expect("choose conflict side");

        assert_eq!(
            std::fs::read_to_string(temp.path().join("file.txt")).unwrap(),
            expected
        );
        let resolved = backend.status().expect("read resolved status");
        assert!(resolved.iter().all(|entry| !entry.is_conflict()));
        if side != ConflictSide::Ours {
            assert_eq!(resolved.len(), 1);
            assert_eq!(resolved[0].index, 'M');
            assert_eq!(resolved[0].worktree, ' ');
        } else {
            assert!(
                resolved.is_empty(),
                "choosing ours may leave no staged tree diff"
            );
        }
        git_ok(temp.path(), &["merge", "--abort"]);
    }
}

#[test]
fn choosing_conflict_side_previews_without_staging_until_confirmed() {
    let temp = conflicted_repository();
    let backend = backend::open(temp.path()).expect("open repository");

    backend
        .choose_conflict_side(&GitPath::from("file.txt"), ConflictSide::Theirs)
        .expect("preview incoming side");

    assert_eq!(
        std::fs::read_to_string(temp.path().join("file.txt")).unwrap(),
        "theirs\n"
    );
    let unresolved = backend
        .status()
        .expect("conflict remains until confirmation");
    assert_eq!(unresolved.len(), 1);
    assert!(unresolved[0].is_conflict());

    backend
        .stage(&GitPath::from("file.txt"))
        .expect("confirm result by staging");
    let confirmed = backend.status().expect("read confirmed status");
    assert!(confirmed.iter().all(|entry| !entry.is_conflict()));
    assert_eq!(confirmed.len(), 1);
    assert_eq!(confirmed[0].index, 'M');
}

#[test]
fn index_patches_stage_and_unstage_only_the_selected_hunk() {
    let temp = tempfile::tempdir().expect("create hunk staging repository");
    let path = temp.path();
    git_ok(path, &["init", "--quiet", "--initial-branch=main"]);
    configure_user(path);
    let base = "first base\ncontext 1\ncontext 2\ncontext 3\ncontext 4\ncontext 5\ncontext 6\ncontext 7\ncontext 8\ncontext 9\ncontext 10\nsecond base\ncontext 11\ncontext 12\ncontext 13\ncontext 14\ncontext 15\ncontext 16\ncontext 17\ncontext 18\ncontext 19\ncontext 20\nthird base\n";
    std::fs::write(path.join("file.txt"), base).unwrap();
    git_ok(path, &["add", "file.txt"]);
    git_ok(path, &["commit", "--quiet", "-m", "base file"]);
    std::fs::write(
        path.join("file.txt"),
        base.replace("first base", "first ours")
            .replace("third base", "third ours"),
    )
    .unwrap();
    let backend = backend::open(path).expect("open repository");

    let diff = backend
        .diff(&GitPath::from("file.txt"), DiffTarget::Worktree)
        .unwrap();
    assert_eq!(
        diff.lines().filter(|line| line.starts_with("@@")).count(),
        2
    );
    assert_eq!(
        backend
            .diff_hunk_counts(&GitPath::from("file.txt"))
            .unwrap(),
        (0, 2)
    );
    backend
        .apply_hunk(&GitPath::from("file.txt"), DiffTarget::Worktree, 0)
        .expect("stage first hunk");
    let staged = git_ok(path, &["diff", "--cached", "--", "file.txt"]);
    let unstaged = git_ok(path, &["diff", "--", "file.txt"]);
    assert!(staged.contains("+first ours"));
    assert!(!staged.contains("+third ours"));
    assert!(unstaged.contains("+third ours"));
    assert!(!unstaged.contains("+first ours"));
    assert_eq!(
        backend
            .diff_hunk_counts(&GitPath::from("file.txt"))
            .unwrap(),
        (1, 1)
    );

    backend
        .apply_hunk(&GitPath::from("file.txt"), DiffTarget::Index, 0)
        .expect("unstage the selected cached hunk");
    assert!(git_ok(path, &["diff", "--cached", "--", "file.txt"]).is_empty());
    let unstaged = git_ok(path, &["diff", "--", "file.txt"]);
    assert!(unstaged.contains("+first ours"));
    assert!(unstaged.contains("+third ours"));
    assert_eq!(
        backend
            .diff_hunk_counts(&GitPath::from("file.txt"))
            .unwrap(),
        (0, 2)
    );
}

#[test]
fn worktree_patch_discards_only_the_selected_hunk() {
    let temp = tempfile::tempdir().expect("create hunk discard repository");
    let path = temp.path();
    git_ok(path, &["init", "--quiet", "--initial-branch=main"]);
    configure_user(path);
    let base = "first base\ncontext 1\ncontext 2\ncontext 3\ncontext 4\ncontext 5\ncontext 6\ncontext 7\ncontext 8\ncontext 9\ncontext 10\nsecond base\ncontext 11\ncontext 12\ncontext 13\ncontext 14\ncontext 15\ncontext 16\ncontext 17\ncontext 18\ncontext 19\ncontext 20\nthird base\n";
    std::fs::write(path.join("file.txt"), base).unwrap();
    git_ok(path, &["add", "file.txt"]);
    git_ok(path, &["commit", "--quiet", "-m", "base file"]);
    std::fs::write(
        path.join("file.txt"),
        base.replace("first base", "first ours")
            .replace("third base", "third ours"),
    )
    .unwrap();
    let backend = backend::open(path).expect("open repository");

    backend
        .discard_diff_hunk(&GitPath::from("file.txt"), 0)
        .expect("discard first hunk");
    let worktree = std::fs::read_to_string(path.join("file.txt")).unwrap();
    assert!(worktree.contains("first base"));
    assert!(worktree.contains("third ours"));
    assert!(!worktree.contains("first ours"));
}

#[test]
fn worktree_patch_discards_only_the_selected_line() {
    let temp = tempfile::tempdir().expect("create line discard repository");
    let path = temp.path();
    git_ok(path, &["init", "--quiet", "--initial-branch=main"]);
    configure_user(path);
    std::fs::write(path.join("file.txt"), "alpha\nbeta\ngamma\ndelta\n").unwrap();
    git_ok(path, &["add", "file.txt"]);
    git_ok(path, &["commit", "--quiet", "-m", "base file"]);
    std::fs::write(
        path.join("file.txt"),
        "alpha\nbeta changed\ngamma changed\ndelta\n",
    )
    .unwrap();
    let backend = backend::open(path).expect("open repository");
    let selected = DiffLineSelection {
        old_line: None,
        new_line: Some(2),
        text: "+beta changed".into(),
    };

    backend
        .discard_diff_line(&GitPath::from("file.txt"), &selected)
        .expect("discard selected added line");
    let worktree = std::fs::read_to_string(path.join("file.txt")).unwrap();
    assert!(!worktree.contains("beta changed"));
    assert!(worktree.contains("gamma changed"));
}

#[test]
fn index_patch_can_stage_and_unstage_one_changed_line() {
    let temp = tempfile::tempdir().expect("create line staging repository");
    let path = temp.path();
    git_ok(path, &["init", "--quiet", "--initial-branch=main"]);
    configure_user(path);
    std::fs::write(path.join("file.txt"), "alpha\nbeta\ngamma\n").unwrap();
    git_ok(path, &["add", "file.txt"]);
    git_ok(path, &["commit", "--quiet", "-m", "base file"]);
    std::fs::write(
        path.join("file.txt"),
        "alpha\nbeta changed\ngamma changed\n",
    )
    .unwrap();
    let backend = backend::open(path).expect("open repository");
    let selected = DiffLineSelection {
        old_line: None,
        new_line: Some(2),
        text: "+beta changed".into(),
    };

    backend
        .apply_diff_line(&GitPath::from("file.txt"), DiffTarget::Worktree, &selected)
        .expect("stage the selected added line only");
    let staged = git_ok(path, &["diff", "--cached", "--", "file.txt"]);
    let unstaged = git_ok(path, &["diff", "--", "file.txt"]);
    assert!(
        staged.contains("+beta changed"),
        "selected line missing from index:\n{staged}"
    );
    assert!(!staged.contains("+gamma changed"));
    assert!(unstaged.contains("gamma changed"));

    let staged_diff = backend
        .diff(&GitPath::from("file.txt"), DiffTarget::Index)
        .unwrap();
    let new_line = staged_diff
        .lines()
        .find(|line| line.starts_with("+beta changed"))
        .expect("staged added line")
        .to_string();
    let selected = DiffLineSelection {
        old_line: None,
        new_line: Some(3),
        text: new_line,
    };
    backend
        .apply_diff_line(&GitPath::from("file.txt"), DiffTarget::Index, &selected)
        .unwrap_or_else(|error| panic!("unstage the selected added line: {error}\n{staged_diff}"));
    assert!(git_ok(path, &["diff", "--cached", "--", "file.txt"]).is_empty());
    let unstaged = git_ok(path, &["diff", "--", "file.txt"]);
    assert!(unstaged.contains("+beta changed"));
    assert!(unstaged.contains("+gamma changed"));

    let selected = DiffLineSelection {
        old_line: Some(2),
        new_line: None,
        text: "-beta".into(),
    };
    backend
        .apply_diff_line(&GitPath::from("file.txt"), DiffTarget::Worktree, &selected)
        .expect("stage the selected removed line");
    let staged = git_ok(path, &["diff", "--cached", "--", "file.txt"]);
    assert!(staged.contains("-beta"));
    assert!(!staged.contains("-gamma"));
    backend
        .apply_diff_line(&GitPath::from("file.txt"), DiffTarget::Index, &selected)
        .expect("unstage the selected removed line");
    let staged = git_ok(path, &["diff", "--cached", "--", "file.txt"]);
    assert!(
        staged.is_empty(),
        "removed line should be restored to the index base:\n{staged}"
    );
}

#[test]
fn stash_push_apply_pop_and_drop_preserve_worktree_contents() {
    let temp = tempfile::tempdir().expect("create stash repository");
    let path = temp.path();
    git_ok(path, &["init", "--quiet", "--initial-branch=main"]);
    configure_user(path);
    std::fs::write(path.join("tracked.txt"), "base\n").unwrap();
    git_ok(path, &["add", "tracked.txt"]);
    git_ok(path, &["commit", "--quiet", "-m", "base"]);
    std::fs::write(path.join("tracked.txt"), "changed\n").unwrap();
    std::fs::write(path.join("untracked.txt"), "new file\n").unwrap();
    let backend = backend::open(path).expect("open stash repository");

    assert!(backend.stash_list().unwrap().is_empty());
    backend
        .stash_push("before experiment", true)
        .expect("stash tracked and untracked changes");
    let stashes = backend.stash_list().unwrap();
    assert_eq!(stashes.len(), 1);
    assert!(stashes[0].message.contains("before experiment"));
    assert_eq!(
        std::fs::read_to_string(path.join("tracked.txt")).unwrap(),
        "base\n"
    );
    assert!(!path.join("untracked.txt").exists());

    backend
        .stash_apply(&stashes[0].reference)
        .expect("apply stash without dropping it");
    assert_eq!(backend.stash_list().unwrap().len(), 1);
    assert_eq!(
        std::fs::read_to_string(path.join("tracked.txt")).unwrap(),
        "changed\n"
    );
    assert_eq!(
        std::fs::read_to_string(path.join("untracked.txt")).unwrap(),
        "new file\n"
    );

    std::fs::write(path.join("tracked.txt"), "base\n").unwrap();
    std::fs::remove_file(path.join("untracked.txt")).unwrap();
    let applied = backend.stash_list().unwrap()[0].reference.clone();
    backend
        .stash_pop(&applied)
        .expect("pop stash onto clean worktree");
    assert!(backend.stash_list().unwrap().is_empty());
    assert_eq!(
        std::fs::read_to_string(path.join("tracked.txt")).unwrap(),
        "changed\n"
    );
    assert_eq!(
        std::fs::read_to_string(path.join("untracked.txt")).unwrap(),
        "new file\n"
    );

    std::fs::write(path.join("tracked.txt"), "drop me\n").unwrap();
    backend.stash_push("drop test", false).unwrap();
    let entry = backend.stash_list().unwrap().remove(0);
    backend
        .stash_drop(&entry.reference)
        .expect("drop selected stash");
    assert!(backend.stash_list().unwrap().is_empty());
    assert_eq!(
        std::fs::read_to_string(path.join("tracked.txt")).unwrap(),
        "base\n"
    );
    assert_eq!(
        std::fs::read_to_string(path.join("untracked.txt")).unwrap(),
        "new file\n"
    );
}

#[test]
fn reflog_undo_moves_head_and_preserves_index_and_worktree_edits() {
    let (temp, previous, current) = repository();
    let path = temp.path();
    let backend = backend::open(path).expect("open repository");
    assert_eq!(git_ok(path, &["rev-parse", "HEAD"]), current);

    std::fs::write(path.join("file.txt"), "staged edit\n").unwrap();
    backend
        .stage(&GitPath::from("file.txt"))
        .expect("stage an edit");
    std::fs::write(path.join("file.txt"), "unstaged edit\n").unwrap();
    let index_before = git_ok(path, &["write-tree"]);
    let unstaged_before = git_ok(path, &["diff", "--", "file.txt"]);

    let preview = backend
        .undo_options()
        .expect("read HEAD reflog")
        .into_iter()
        .find(|entry| entry.depth == 1)
        .expect("latest commit should be undoable");
    assert_eq!(preview.current_id, current);
    assert_eq!(preview.previous_id, previous);
    assert!(preview.latest_message.contains("tip commit"));

    backend
        .undo_ref_change(&preview)
        .expect("move HEAD back without resetting the index or worktree");
    assert_eq!(git_ok(path, &["rev-parse", "HEAD"]), previous);
    assert_eq!(git_ok(path, &["write-tree"]), index_before);
    assert_eq!(git_ok(path, &["diff", "--", "file.txt"]), unstaged_before);
    assert_eq!(
        std::fs::read_to_string(path.join("file.txt")).unwrap(),
        "unstaged edit\n"
    );
}

#[test]
fn reflog_undo_restores_the_branch_before_checkout() {
    let (temp, _, _) = repository();
    let path = temp.path();
    git_ok(path, &["checkout", "--quiet", "-b", "undo-target"]);
    let backend = backend::open(path).expect("open repository");
    let preview = backend
        .undo_options()
        .expect("read HEAD reflog")
        .into_iter()
        .find(|entry| entry.depth == 1)
        .expect("checkout should be undoable");
    assert!(preview
        .latest_message
        .starts_with("checkout: moving from main to undo-target"));
    assert_eq!(preview.restore_branch.as_deref(), Some("main"));

    backend
        .undo_ref_change(&preview)
        .expect("check out the branch that was active previously");
    assert_eq!(git_ok(path, &["branch", "--show-current"]), "main");
}

#[test]
fn reflog_undo_rejects_a_stale_confirmation() {
    let (temp, _, _) = repository();
    let path = temp.path();
    let backend = backend::open(path).expect("open repository");
    let preview = backend
        .undo_options()
        .expect("read HEAD reflog")
        .into_iter()
        .find(|entry| entry.depth == 1)
        .expect("latest commit should be undoable");

    std::fs::write(path.join("file.txt"), "external commit\n").unwrap();
    git_ok(path, &["commit", "--quiet", "-am", "external commit"]);
    let current = git_ok(path, &["rev-parse", "HEAD"]);
    let error = backend
        .undo_ref_change(&preview)
        .expect_err("the confirmation should be invalidated by a new commit");

    assert!(error.to_string().contains("history changed"));
    assert_eq!(git_ok(path, &["rev-parse", "HEAD"]), current);
}

#[test]
fn reflog_undo_rebase_uses_the_original_branch_tip() {
    let temp = tempfile::tempdir().expect("create rebase undo repository");
    let path = temp.path();
    git_ok(path, &["init", "--quiet", "--initial-branch=main"]);
    configure_user(path);
    std::fs::write(path.join("root.txt"), "root\n").unwrap();
    git_ok(path, &["add", "root.txt"]);
    git_ok(path, &["commit", "--quiet", "-m", "root"]);

    git_ok(path, &["checkout", "--quiet", "-b", "feature"]);
    std::fs::write(path.join("feature.txt"), "feature\n").unwrap();
    git_ok(path, &["add", "feature.txt"]);
    git_ok(path, &["commit", "--quiet", "-m", "feature commit"]);
    let original_feature = git_ok(path, &["rev-parse", "HEAD"]);

    git_ok(path, &["checkout", "--quiet", "main"]);
    std::fs::write(path.join("main.txt"), "main\n").unwrap();
    git_ok(path, &["add", "main.txt"]);
    git_ok(path, &["commit", "--quiet", "-m", "main commit"]);
    git_ok(path, &["checkout", "--quiet", "feature"]);
    git_ok(path, &["rebase", "--quiet", "main"]);
    let backend = backend::open(path).expect("open repository");

    let preview = backend
        .undo_options()
        .expect("read HEAD reflog")
        .into_iter()
        .find(|entry| entry.depth == 1)
        .expect("completed rebase should be undoable");
    assert!(preview.latest_message.starts_with("rebase (finish):"));
    assert_eq!(preview.previous_id, original_feature);

    backend
        .undo_ref_change(&preview)
        .expect("restore the branch tip from before rebase");
    assert_eq!(git_ok(path, &["branch", "--show-current"]), "feature");
    assert_eq!(git_ok(path, &["rev-parse", "HEAD"]), original_feature);
}

#[test]
fn reflog_undo_can_select_an_older_entry() {
    let (temp, _, _) = repository();
    let path = temp.path();
    let backend = backend::open(path).expect("open repository");
    let older = git_ok(path, &["rev-parse", "HEAD~2"]);
    let option = backend
        .undo_options()
        .expect("list HEAD reflog entries")
        .into_iter()
        .find(|entry| entry.depth == 2)
        .expect("second previous reflog entry should be available");
    assert_eq!(option.previous_id, older);

    backend
        .undo_ref_change(&option)
        .expect("restore the selected older reflog entry");
    assert_eq!(git_ok(path, &["rev-parse", "HEAD"]), older);
}

#[test]
fn fetch_updates_remote_tracking_refs_and_graph() {
    let temp = tempfile::tempdir().expect("create fetch test directory");
    let root = temp.path();
    let remote = root.join("remote.git");
    let local = root.join("local");
    let peer = root.join("peer");
    let remote_arg = remote.to_str().unwrap();
    let local_arg = local.to_str().unwrap();
    let peer_arg = peer.to_str().unwrap();

    git_ok(
        root,
        &[
            "init",
            "--quiet",
            "--bare",
            "--initial-branch=main",
            remote_arg,
        ],
    );
    git_ok(
        root,
        &["init", "--quiet", "--initial-branch=main", local_arg],
    );
    configure_user(&local);
    std::fs::write(local.join("base.txt"), "base\n").unwrap();
    git_ok(&local, &["add", "base.txt"]);
    git_ok(&local, &["commit", "--quiet", "-m", "base"]);
    git_ok(&local, &["remote", "add", "origin", remote_arg]);
    git_ok(
        &local,
        &["push", "--quiet", "--set-upstream", "origin", "main"],
    );
    let initial_remote_head = git_ok(&local, &["rev-parse", "refs/remotes/origin/main"]);
    git_ok(&local, &["remote", "add", "upstream", remote_arg]);
    git_ok(&local, &["config", "branch.main.remote", "upstream"]);
    git_ok(&local, &["config", "branch.main.merge", "refs/heads/main"]);
    git_ok(&local, &["config", "branch.main.pushRemote", "origin"]);
    let backend = backend::open(&local).expect("open local repository");
    assert_eq!(
        backend.default_remote(false).unwrap().as_deref(),
        Some("upstream")
    );
    assert_eq!(
        backend.default_remote(true).unwrap().as_deref(),
        Some("origin")
    );
    assert_eq!(
        backend
            .default_remote_for_branch("main", true)
            .unwrap()
            .as_deref(),
        Some("origin")
    );

    std::fs::write(local.join("local.txt"), "local only\n").unwrap();
    git_ok(&local, &["add", "local.txt"]);
    git_ok(&local, &["commit", "--quiet", "-m", "local update"]);
    backend
        .push("upstream", "main", 0)
        .expect("push to the selected remote");
    let pushed_head = git_ok(&local, &["rev-parse", "HEAD"]);
    assert_eq!(
        git_ok(&local, &["rev-parse", "refs/remotes/upstream/main"]),
        pushed_head
    );
    assert_eq!(
        git_ok(&local, &["rev-parse", "refs/remotes/origin/main"]),
        initial_remote_head
    );

    std::fs::write(local.join("local-second.txt"), "another local commit\n").unwrap();
    git_ok(&local, &["add", "local-second.txt"]);
    git_ok(&local, &["commit", "--quiet", "-m", "another local update"]);

    git_ok(root, &["clone", "--quiet", remote_arg, peer_arg]);
    configure_peer(&peer);
    std::fs::write(peer.join("remote.txt"), "fetched\n").unwrap();
    git_ok(&peer, &["add", "remote.txt"]);
    git_ok(&peer, &["commit", "--quiet", "-m", "remote update"]);
    git_ok(&peer, &["push", "--quiet"]);
    let remote_head = git_ok(&peer, &["rev-parse", "HEAD"]);

    backend.fetch("upstream").expect("fetch selected remote");

    assert_eq!(
        git_ok(&local, &["rev-parse", "refs/remotes/upstream/main"]),
        remote_head
    );
    assert_eq!(
        git_ok(&local, &["rev-parse", "refs/remotes/origin/main"]),
        initial_remote_head
    );
    assert_eq!(
        git_ok(&local, &["config", "branch.main.remote"]),
        "upstream"
    );
    assert_eq!(
        git_ok(&local, &["config", "branch.main.pushRemote"]),
        "origin"
    );
    let graph = backend.build_graph().expect("rebuild graph after fetch");
    assert!(graph.commits.iter().any(|commit| commit.id == remote_head));
    assert!(graph
        .refs
        .iter()
        .any(|reference| { reference.name == "upstream/main" && reference.id == remote_head }));
    let tracking = graph
        .tracking_for_branch("main")
        .expect("main should have upstream tracking data");
    assert_eq!(tracking.upstream, "upstream/main");
    assert_eq!((tracking.ahead, tracking.behind), (1, 1));
}

#[test]
fn fetch_prunes_remote_tracking_branches_deleted_upstream() {
    let temp = tempfile::tempdir().expect("create fetch-prune test directory");
    let root = temp.path();
    let remote = root.join("remote.git");
    let local = root.join("local");
    git_ok(
        root,
        &[
            "init",
            "--quiet",
            "--bare",
            "--initial-branch=main",
            remote.to_str().unwrap(),
        ],
    );
    git_ok(
        root,
        &[
            "init",
            "--quiet",
            "--initial-branch=main",
            local.to_str().unwrap(),
        ],
    );
    configure_user(&local);
    std::fs::write(local.join("base.txt"), "base\n").unwrap();
    git_ok(&local, &["add", "base.txt"]);
    git_ok(&local, &["commit", "--quiet", "-m", "base"]);
    git_ok(
        &local,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    git_ok(
        &local,
        &["push", "--quiet", "--set-upstream", "origin", "main"],
    );
    git_ok(&local, &["checkout", "--quiet", "-b", "stale"]);
    std::fs::write(local.join("stale.txt"), "remote branch\n").unwrap();
    git_ok(&local, &["add", "stale.txt"]);
    git_ok(&local, &["commit", "--quiet", "-m", "stale branch"]);
    git_ok(&local, &["push", "--quiet", "-u", "origin", "stale"]);
    git_ok(&local, &["checkout", "--quiet", "main"]);

    let backend = backend::open(&local).expect("open repository");
    backend.fetch("origin").expect("fetch live remote branch");
    assert!(!git_ok(
        &local,
        &["show-ref", "--verify", "refs/remotes/origin/stale"]
    )
    .is_empty());

    git_ok(&local, &["push", "origin", "--delete", "stale"]);
    backend
        .fetch("origin")
        .expect("fetch after remote deletion");
    assert!(
        !git(
            &local,
            &["show-ref", "--verify", "refs/remotes/origin/stale"]
        )
        .status
        .success(),
        "fetch should remove a deleted remote-tracking branch"
    );
}

#[test]
fn branch_with_a_deleted_upstream_is_reported_as_gone() {
    let remote = tempfile::tempdir().expect("create remote directory");
    let remote_path = remote.path().join("origin.git");
    git_ok(
        remote.path(),
        &[
            "init",
            "--quiet",
            "--bare",
            "--initial-branch=main",
            remote_path.to_str().unwrap(),
        ],
    );
    let local = tempfile::tempdir().expect("create repository directory");
    let path = local.path();
    git_ok(path, &["init", "--quiet", "--initial-branch=main"]);
    configure_user(path);
    std::fs::write(path.join("file.txt"), "base\n").unwrap();
    git_ok(path, &["add", "file.txt"]);
    git_ok(path, &["commit", "--quiet", "-m", "base"]);
    git_ok(
        path,
        &["remote", "add", "origin", remote_path.to_str().unwrap()],
    );
    git_ok(
        path,
        &["push", "--quiet", "--set-upstream", "origin", "main"],
    );

    let backend = backend::open(path).expect("open repository");
    let graph = backend.build_graph().expect("build graph");
    let tracking = graph
        .tracking_for_branch("main")
        .expect("main should have upstream tracking data");
    assert!(!tracking.gone);

    // Simulate the remote deleting the branch and a fetch pruning the
    // remote-tracking ref locally.
    git_ok(path, &["update-ref", "-d", "refs/remotes/origin/main"]);
    let graph = backend.build_graph().expect("rebuild graph");
    let tracking = graph
        .tracking_for_branch("main")
        .expect("gone upstreams are still reported");
    assert!(tracking.gone);
}

#[test]
fn repository_without_remotes_has_no_remote_choices() {
    let (temp, _, _) = repository();
    let backend = backend::open(temp.path()).expect("open repository");
    assert!(backend
        .remotes()
        .expect("list configured remotes")
        .is_empty());
}

#[test]
fn remote_branch_rename_and_delete_use_the_configured_upstream() {
    let repository = tempfile::tempdir().expect("create repository");
    let path = repository.path();
    git_ok(path, &["init", "--quiet", "--initial-branch=main"]);
    configure_user(path);
    std::fs::write(path.join("file.txt"), "base\n").unwrap();
    git_ok(path, &["add", "file.txt"]);
    git_ok(path, &["commit", "--quiet", "-m", "base"]);

    let remote_dir = tempfile::tempdir().expect("create remote directory");
    let remote_path = remote_dir.path().join("upstream.git");
    git_ok(
        path,
        &[
            "init",
            "--quiet",
            "--bare",
            "--initial-branch=main",
            remote_path.to_str().unwrap(),
        ],
    );
    git_ok(
        path,
        &["remote", "add", "upstream", remote_path.to_str().unwrap()],
    );
    git_ok(path, &["branch", "feature"]);
    git_ok(path, &["checkout", "--quiet", "feature"]);
    git_ok(
        path,
        &[
            "push",
            "--quiet",
            "--set-upstream",
            "upstream",
            "feature:team/feature",
        ],
    );
    git_ok(path, &["checkout", "--quiet", "main"]);

    let backend = backend::open(path).expect("open repository");
    git_ok(path, &["push", "upstream", "main:feature"]);
    assert!(backend
        .rename_branch(
            "feature",
            "feature",
            Some(&backend.prepare_branch_update("feature").unwrap())
        )
        .is_err());
    let delete_plan = backend.prepare_branch_update("feature").unwrap();
    let linked = remote_dir.path().join("linked");
    git_ok(
        path,
        &["worktree", "add", linked.to_str().unwrap(), "feature"],
    );
    git_ok(&linked, &["commit", "--allow-empty", "-m", "local only"]);
    assert!(backend
        .delete_branch("feature", Some(&delete_plan))
        .is_err());
    assert_eq!(
        git_ok(&remote_path, &["rev-parse", "team/feature"]),
        git_ok(path, &["rev-parse", "main"])
    );
    git_ok(path, &["worktree", "remove", linked.to_str().unwrap()]);
    backend
        .rename_branch(
            "feature",
            "renamed",
            Some(&backend.prepare_branch_update("feature").unwrap()),
        )
        .expect("rename local and upstream branch");
    assert!(git(
        path,
        &["show-ref", "--verify", "--quiet", "refs/heads/renamed"]
    )
    .status
    .success());
    assert!(!git(
        path,
        &["show-ref", "--verify", "--quiet", "refs/heads/feature"]
    )
    .status
    .success());
    assert!(git(
        &remote_path,
        &["show-ref", "--verify", "--quiet", "refs/heads/renamed"]
    )
    .status
    .success());
    assert!(!git(
        &remote_path,
        &["show-ref", "--verify", "--quiet", "refs/heads/team/feature"]
    )
    .status
    .success());
    assert_eq!(
        git_ok(path, &["config", "branch.renamed.remote"]),
        "upstream"
    );
    assert_eq!(
        git_ok(path, &["config", "branch.renamed.merge"]),
        "refs/heads/renamed"
    );

    assert_eq!(
        git_ok(&remote_path, &["rev-parse", "renamed"]),
        git_ok(path, &["rev-parse", "main"])
    );
    assert!(git(
        &remote_path,
        &["show-ref", "--verify", "refs/heads/feature"]
    )
    .status
    .success());

    // Advance the remote after ls-remote returns, before receive-pack
    // advertises refs. Without the explicit lease, Git would accept deletion.
    git_ok(path, &["branch", "race", "main"]);
    git_ok(path, &["push", "-u", "upstream", "race"]);
    git_ok(path, &["push", "upstream", "renamed:peer-tip"]);
    let plan = backend.prepare_branch_update("race").unwrap();
    git_ok(
        path,
        &[
            "config",
            "remote.upstream.receivepack",
            r#"sh -c 'git -C "$1" update-ref refs/heads/race refs/heads/peer-tip && exec git-receive-pack "$1"' sh"#,
        ],
    );
    assert!(backend.delete_branch("race", Some(&plan)).is_err());
    assert_eq!(
        git_ok(&remote_path, &["rev-parse", "race"]),
        git_ok(path, &["rev-parse", "renamed"])
    );
    assert_eq!(git_ok(path, &["rev-parse", "race"]), plan.old_tip);
    git_ok(path, &["config", "--unset", "remote.upstream.receivepack"]);

    // A locked local ref forces the remote-first delete to roll back.
    let lock = path.join(".git/refs/heads/renamed.lock");
    std::fs::write(&lock, "").unwrap();
    assert!(backend
        .delete_branch(
            "renamed",
            Some(&backend.prepare_branch_update("renamed").unwrap())
        )
        .is_err());
    std::fs::remove_file(lock).unwrap();
    assert_eq!(
        git_ok(&remote_path, &["rev-parse", "renamed"]),
        git_ok(path, &["rev-parse", "main"])
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        git_ok(path, &["branch", "protected", "main"]);
        git_ok(path, &["checkout", "--quiet", "protected"]);
        git_ok(
            path,
            &["push", "--quiet", "--set-upstream", "upstream", "protected"],
        );
        git_ok(path, &["checkout", "--quiet", "main"]);
        let hook = remote_path.join("hooks/pre-receive");
        std::fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
        let mut permissions = std::fs::metadata(&hook).unwrap().permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&hook, permissions).unwrap();

        assert!(backend
            .rename_branch(
                "protected",
                "protected-new",
                Some(&backend.prepare_branch_update("protected").unwrap())
            )
            .is_err());
        assert!(git(
            path,
            &["show-ref", "--verify", "--quiet", "refs/heads/protected"]
        )
        .status
        .success());
        assert!(!git(
            path,
            &[
                "show-ref",
                "--verify",
                "--quiet",
                "refs/heads/protected-new"
            ]
        )
        .status
        .success());
        assert!(git(
            &remote_path,
            &["show-ref", "--verify", "--quiet", "refs/heads/protected"]
        )
        .status
        .success());

        assert!(backend
            .delete_branch(
                "protected",
                Some(&backend.prepare_branch_update("protected").unwrap())
            )
            .is_err());
        assert!(git(
            path,
            &["show-ref", "--verify", "--quiet", "refs/heads/protected"]
        )
        .status
        .success());
        assert!(git(
            &remote_path,
            &["show-ref", "--verify", "--quiet", "refs/heads/protected"]
        )
        .status
        .success());
        std::fs::remove_file(hook).unwrap();
    }

    git_ok(path, &["checkout", "--quiet", "main"]);
    git_ok(path, &["branch", "-m", "renamed", "local-alias"]);
    git_ok(path, &["push", "upstream", "main:local-alias"]);
    backend
        .delete_branch(
            "local-alias",
            Some(&backend.prepare_branch_update("local-alias").unwrap()),
        )
        .expect("delete local and upstream branch");
    assert!(!git(
        path,
        &["show-ref", "--verify", "--quiet", "refs/heads/local-alias"]
    )
    .status
    .success());
    assert!(!git(
        &remote_path,
        &["show-ref", "--verify", "--quiet", "refs/heads/renamed"]
    )
    .status
    .success());
    assert_eq!(
        git_ok(&remote_path, &["rev-parse", "local-alias"]),
        git_ok(path, &["rev-parse", "main"])
    );
}

#[test]
fn oversized_files_are_not_diffed() {
    let temp = tempfile::tempdir().expect("create oversized repository");
    let path = temp.path();
    git_ok(path, &["init", "--quiet", "--initial-branch=main"]);
    configure_user(path);
    // Force a low threshold so the test stays small and fast.
    git_ok(path, &["config", "core.bigFileThreshold", "1k"]);
    std::fs::write(path.join("big.txt"), "small\n").unwrap();
    std::fs::write(path.join("small.txt"), "small\n").unwrap();
    git_ok(path, &["add", "big.txt", "small.txt"]);
    git_ok(path, &["commit", "--quiet", "-m", "base"]);
    let big = "x".repeat(4096);
    std::fs::write(path.join("big.txt"), format!("{big}\n")).unwrap();
    std::fs::write(path.join("small.txt"), "changed\n").unwrap();
    let backend = backend::open(path).expect("open repository");

    let diff = backend
        .diff(&GitPath::from("big.txt"), DiffTarget::Worktree)
        .expect("diff oversized file");
    assert!(
        diff.contains("larger than"),
        "oversized files should explain themselves instead of returning content:\n{diff}"
    );
    assert!(
        !diff.contains(&big),
        "oversized content must not be included"
    );
    assert_eq!(
        backend
            .diff_hunk_counts(&GitPath::from("big.txt"))
            .expect("hunk counts"),
        (0, 0)
    );
    // Git itself reports no line counts above `core.bigFileThreshold`, so the
    // row shows zeros rather than a misleading count.
    assert_eq!(
        backend
            .diff_stats(&GitPath::from("big.txt"), false)
            .expect("stats"),
        (0, 0)
    );

    // A large staged blob must be guarded even if the worktree copy is small.
    std::fs::write(path.join("big.txt"), format!("{big}\n")).unwrap();
    git_ok(path, &["add", "big.txt"]);
    std::fs::write(path.join("big.txt"), "small again\n").unwrap();
    let staged = backend
        .diff(&GitPath::from("big.txt"), DiffTarget::Index)
        .expect("diff oversized staged blob");
    assert!(
        staged.contains("larger than"),
        "staged blob was diffed:\n{staged}"
    );
    assert_eq!(
        backend
            .diff_hunk_counts(&GitPath::from("big.txt"))
            .expect("staged hunk counts"),
        (0, 0)
    );
    assert_eq!(
        backend
            .diff_stats(&GitPath::from("big.txt"), true)
            .expect("staged stats"),
        (0, 0)
    );

    // Untracked paths take a separate --no-index path and need the same guard.
    std::fs::write(path.join("loose.txt"), format!("{big}\n")).unwrap();
    let loose = backend
        .diff(&GitPath::from("loose.txt"), DiffTarget::Worktree)
        .expect("diff oversized untracked file");
    assert!(
        loose.contains("larger than"),
        "untracked file was diffed:\n{loose}"
    );
    assert!(
        !loose.contains(&big),
        "oversized untracked content was included"
    );
    assert_eq!(
        backend
            .diff_hunk_counts(&GitPath::from("loose.txt"))
            .expect("untracked hunk counts"),
        (0, 0)
    );
    assert_eq!(
        backend
            .diff_stats(&GitPath::from("loose.txt"), false)
            .expect("untracked stats"),
        (0, 0)
    );

    // A file under the limit is diffed normally.
    let small = backend
        .diff(&GitPath::from("small.txt"), DiffTarget::Worktree)
        .expect("diff small file");
    assert!(
        small.contains("+changed"),
        "small files still diff:\n{small}"
    );
}

#[test]
fn oversized_conflict_stages_are_not_loaded_into_the_resolver() {
    let temp = tempfile::tempdir().expect("create conflict repository");
    let path = temp.path();
    git_ok(path, &["init", "--quiet", "--initial-branch=main"]);
    configure_user(path);
    git_ok(path, &["config", "core.bigFileThreshold", "1k"]);
    std::fs::write(path.join("large.txt"), "base\n").unwrap();
    git_ok(path, &["add", "large.txt"]);
    git_ok(path, &["commit", "--quiet", "-m", "base"]);

    let ours = format!("{}\n", "ours".repeat(1024));
    let theirs = format!("{}\n", "theirs".repeat(1024));
    git_ok(path, &["checkout", "--quiet", "-b", "feature"]);
    std::fs::write(path.join("large.txt"), &theirs).unwrap();
    git_ok(path, &["commit", "--quiet", "-am", "theirs"]);
    git_ok(path, &["checkout", "--quiet", "main"]);
    std::fs::write(path.join("large.txt"), &ours).unwrap();
    git_ok(path, &["commit", "--quiet", "-am", "ours"]);
    assert!(!git(path, &["merge", "--no-ff", "feature"]).status.success());

    let backend = backend::open(path).expect("open conflicted repository");
    let diff = backend
        .diff(&GitPath::from("large.txt"), DiffTarget::Worktree)
        .expect("large conflict notice");
    assert!(
        diff.contains("larger than"),
        "conflict diff was loaded:\n{diff}"
    );
    assert!(backend
        .conflict_versions(&GitPath::from("large.txt"))
        .expect("large conflict stages")
        .is_none());
}

#[test]
fn untracked_files_render_as_all_added_diffs() {
    let temp = tempfile::tempdir().expect("create untracked repository");
    let path = temp.path();
    git_ok(path, &["init", "--quiet", "--initial-branch=main"]);
    configure_user(path);
    std::fs::write(path.join("tracked.txt"), "tracked\n").unwrap();
    git_ok(path, &["add", "tracked.txt"]);
    git_ok(path, &["commit", "--quiet", "-m", "base"]);
    std::fs::write(path.join("brand-new.txt"), "alpha\nbeta\n").unwrap();
    let backend = backend::open(path).expect("open repository");

    let diff = backend
        .diff(&GitPath::from("brand-new.txt"), DiffTarget::Worktree)
        .expect("diff untracked file");
    assert!(
        diff.contains("@@ -0,0 +1,2 @@"),
        "expected an all-added hunk:\n{diff}"
    );
    assert!(
        diff.contains("+alpha") && diff.contains("+beta"),
        "content missing:\n{diff}"
    );
    assert!(
        !diff.contains("-alpha"),
        "untracked files have no deletions:\n{diff}"
    );

    assert_eq!(
        backend
            .diff_stats(&GitPath::from("brand-new.txt"), false)
            .expect("numstat"),
        (2, 0)
    );
    assert_eq!(
        backend
            .diff_hunk_counts(&GitPath::from("brand-new.txt"))
            .expect("hunk counts"),
        (0, 1)
    );
    // A tracked file keeps using the ordinary diff path.
    std::fs::write(path.join("tracked.txt"), "tracked changed\n").unwrap();
    let tracked = backend
        .diff(&GitPath::from("tracked.txt"), DiffTarget::Worktree)
        .expect("diff tracked file");
    assert!(tracked.contains("-tracked") && tracked.contains("+tracked changed"));

    // Hunk-staging an untracked file stages the whole new file.
    backend
        .apply_hunk(&GitPath::from("brand-new.txt"), DiffTarget::Worktree, 0)
        .expect("stage the untracked hunk");
    let staged = git_ok(
        path,
        &["diff", "--cached", "--numstat", "--", "brand-new.txt"],
    );
    assert_eq!(staged, "2\t0\tbrand-new.txt");
    assert!(git_ok(path, &["status", "--porcelain", "--", "brand-new.txt"]).starts_with("A "));
}

#[test]
fn status_diff_stats_batch_tracked_paths_and_keep_pathspecs_literal() {
    let temp = tempfile::tempdir().expect("create repository");
    let path = temp.path();
    git_ok(path, &["init", "--quiet", "--initial-branch=main"]);
    configure_user(path);
    std::fs::write(path.join("alpha.txt"), "alpha base\n").unwrap();
    std::fs::write(path.join("literal[1].txt"), "bracket base\n").unwrap();
    git_ok(path, &["add", "."]);
    git_ok(path, &["commit", "--quiet", "-m", "base"]);

    std::fs::write(path.join("alpha.txt"), "alpha worktree\n").unwrap();
    std::fs::write(path.join("literal[1].txt"), "bracket staged\n").unwrap();
    git_ok(path, &["add", "--", "literal[1].txt"]);
    std::fs::write(path.join("literal[1].txt"), "bracket worktree\n").unwrap();
    std::fs::write(path.join("loose.txt"), "one\ntwo\n").unwrap();

    let backend = backend::open(path).expect("open repository");
    let status = backend.status().expect("read status");
    let stats = backend
        .status_diff_stats(&status)
        .expect("collect batched stats");
    let stats_for = |path: &str, staged: bool| {
        stats
            .iter()
            .find(|stat| stat.path == path && stat.staged == staged)
            .map(|stat| (stat.added, stat.removed))
    };

    assert_eq!(stats_for("alpha.txt", false), Some((1, 1)));
    assert_eq!(stats_for("alpha.txt", true), Some((0, 0)));
    assert_eq!(stats_for("literal[1].txt", true), Some((1, 1)));
    assert_eq!(stats_for("literal[1].txt", false), Some((1, 1)));
    assert_eq!(stats_for("loose.txt", false), Some((2, 0)));

    let literal_path = GitPath::from("literal[1].txt");
    assert!(backend
        .diff(&literal_path, DiffTarget::Worktree)
        .unwrap()
        .contains("+bracket worktree"));
    backend
        .stage(&literal_path)
        .expect("pathspec metacharacters remain literal when staging");
}

#[cfg(target_os = "linux")]
#[test]
fn non_utf8_paths_remain_operable_without_lossy_round_tripping() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let temp = tempfile::tempdir().expect("create repository");
    let path = temp.path();
    git_ok(path, &["init", "--quiet", "--initial-branch=main"]);
    configure_user(path);
    std::fs::write(path.join("base.txt"), "base\n").unwrap();
    git_ok(path, &["add", "base.txt"]);
    git_ok(path, &["commit", "--quiet", "-m", "base"]);

    let name = OsString::from_vec(b"non-utf8-\xff.txt".to_vec());
    std::fs::write(path.join(&name), "untracked content\n").unwrap();
    let backend = backend::open(path).expect("open repository");
    let status = backend.status().expect("read status");
    let entry = status
        .iter()
        .find(|entry| entry.path.as_bytes() == b"non-utf8-\xff.txt")
        .expect("retain the original filename bytes");
    assert!(entry.path.display().contains("\\xFF"));

    let diff = backend
        .diff(&entry.path, DiffTarget::Worktree)
        .expect("diff non-UTF-8 path");
    assert!(diff.contains("+untracked content"));
    assert_eq!(backend.diff_stats(&entry.path, false).unwrap(), (1, 0));
    backend.stage(&entry.path).expect("stage non-UTF-8 path");
    assert!(git(path, &["diff", "--cached", "--name-only", "-z"])
        .stdout
        .windows(b"non-utf8-\xff.txt".len())
        .any(|window| window == b"non-utf8-\xff.txt"));
}

#[test]
fn commit_diff_stats_batch_reports_every_changed_path() {
    let temp = tempfile::tempdir().expect("create diff stats repository");
    let path = temp.path();
    git_ok(path, &["init", "--quiet", "--initial-branch=main"]);
    configure_user(path);
    std::fs::write(path.join("one.txt"), "before\nkeep\n").unwrap();
    std::fs::write(path.join("two.txt"), "remove me\n").unwrap();
    git_ok(path, &["add", "one.txt", "two.txt"]);
    git_ok(path, &["commit", "--quiet", "-m", "base"]);
    std::fs::write(path.join("one.txt"), "after\nkeep\nextra\n").unwrap();
    std::fs::remove_file(path.join("two.txt")).unwrap();
    git_ok(path, &["add", "one.txt", "two.txt"]);
    git_ok(path, &["commit", "--quiet", "-m", "change two files"]);

    let backend = backend::open(path).expect("open diff stats repository");
    let head = git_ok(path, &["rev-parse", "HEAD"]);
    let stats = backend
        .commit_diff_stats(&head)
        .expect("read batched numstat");
    let stats = stats
        .into_iter()
        .map(|(path, added, removed)| (path, (added, removed)))
        .collect::<std::collections::HashMap<_, _>>();
    assert_eq!(stats.get(&GitPath::from("one.txt")), Some(&(2, 1)));
    assert_eq!(stats.get(&GitPath::from("two.txt")), Some(&(0, 1)));
}

#[test]
fn full_file_diff_context_covers_worktree_index_and_history() {
    let temp = tempfile::tempdir().expect("create repository");
    let path = temp.path();
    git_ok(path, &["init", "--quiet", "--initial-branch=main"]);
    configure_user(path);
    let original = (1..=40)
        .map(|line| format!("line {line}\n"))
        .collect::<String>();
    std::fs::write(path.join("file.txt"), &original).unwrap();
    git_ok(path, &["add", "file.txt"]);
    git_ok(path, &["commit", "--quiet", "-m", "base"]);

    let changed = original
        .replace("line 2\n", "changed 2\n")
        .replace("line 38\n", "changed 38\n");
    std::fs::write(path.join("file.txt"), changed).unwrap();
    let backend = backend::open(path).unwrap();
    let path_in_repo = GitPath::from("file.txt");
    let entry = backend
        .status()
        .unwrap()
        .into_iter()
        .find(|entry| entry.path == path_in_repo)
        .unwrap();
    let worktree = backend
        .diff_entry_presentation(&entry, DiffTarget::Worktree, true)
        .unwrap();
    assert!(worktree.display.contains("line 20"));
    assert!(!worktree.patch.contains("line 20"));
    assert_eq!(worktree.patch.matches("@@").count(), 4);

    backend
        .apply_hunk(&path_in_repo, DiffTarget::Worktree, 0)
        .unwrap();
    let entry = backend
        .status()
        .unwrap()
        .into_iter()
        .find(|entry| entry.path == path_in_repo)
        .unwrap();
    let staged = backend
        .diff_entry_presentation(&entry, DiffTarget::Index, true)
        .unwrap();
    assert!(staged.display.contains("line 20"));
    assert!(!staged.patch.contains("line 20"));
    assert!(staged.display.contains("changed 2"));
    assert!(!staged.display.contains("changed 38"));
    assert!(staged.patch.contains("+changed 2"));
    assert!(!staged.patch.contains("+changed 38"));
    let remaining = backend
        .diff_entry_presentation(&entry, DiffTarget::Worktree, true)
        .unwrap();
    assert!(remaining.display.contains("changed 38"));
    assert!(!remaining.patch.contains("+changed 2"));
    assert!(remaining.patch.contains("+changed 38"));

    git_ok(path, &["add", "file.txt"]);
    git_ok(path, &["commit", "--quiet", "-m", "change distant lines"]);
    let commit = git_ok(path, &["rev-parse", "HEAD"]);
    let historical = backend
        .commit_diff_presentation(&commit, &path_in_repo, true)
        .unwrap();
    assert!(historical.display.contains("line 20"));
    assert!(!historical.patch.contains("line 20"));
}

#[test]
fn merge_commit_files_diff_and_stats_compare_against_first_parent() {
    let (temp, merge_commit) = merge_repository();
    let backend = backend::open(temp.path()).expect("open merge repository");

    let files = backend
        .commit_files(&merge_commit)
        .expect("list merge changes");
    assert!(
        files.iter().any(|entry| entry.path == "side.txt"),
        "merge's first-parent changes should include side.txt: {files:?}"
    );
    let diff = backend
        .commit_diff(&merge_commit, &GitPath::from("side.txt"))
        .expect("get first-parent merge diff");
    assert!(
        diff.contains("+side"),
        "merge diff should show the incoming file:\n{diff}"
    );
    let stats = backend
        .commit_diff_stats(&merge_commit)
        .expect("get first-parent merge numstat");
    assert!(
        stats
            .iter()
            .any(|(path, added, removed)| { path == "side.txt" && *added == 1 && *removed == 0 }),
        "merge stats should include the incoming file: {stats:?}"
    );
}

#[test]
fn root_commit_files_and_diff_are_not_empty() {
    let (temp, _, _) = repository();
    let path = temp.path();
    let root = git_ok(path, &["rev-parse", "HEAD~2"]);
    let backend = backend::open(path).expect("open repository");

    assert!(backend
        .commit_files(&root)
        .expect("list root files")
        .iter()
        .any(|entry| entry.path == "file.txt"));
    assert!(backend
        .commit_diff(&root, &GitPath::from("file.txt"))
        .expect("diff root file")
        .contains("+root"));
}

#[test]
fn graph_pages_are_exact_prefixes_of_the_full_graph() {
    let (temp, _, _) = repository();
    let backend = backend::open(temp.path()).expect("open repository");
    let full = backend.build_graph().expect("build complete graph");

    // A one-commit page is a prefix and reports that more history remains.
    let first = backend.graph_window(0, 1).expect("first page");
    assert_eq!(first.commits.len(), 1);
    assert_eq!(first.commits[0].id, full.commits[0].id);
    assert!(!first.complete, "one commit cannot be the whole history");
    assert_eq!(first.refs, full.refs);
    assert_eq!(first.head_id, full.head_id);

    // Paging through in chunks reassembles the full order exactly.
    let mut paged = Vec::new();
    let mut skip = 0;
    loop {
        let page = backend.graph_window(skip, 2).expect("page");
        let count = page.commits.len();
        paged.extend(page.commits.into_iter().map(|commit| commit.id));
        skip += count;
        if page.complete {
            break;
        }
        assert!(count > 0, "incomplete page must make progress");
    }
    assert_eq!(
        paged,
        full.commits
            .iter()
            .map(|commit| commit.id.clone())
            .collect::<Vec<_>>()
    );

    // The final page reports completion.
    let last = backend
        .graph_window(full.commits.len().saturating_sub(1), 5)
        .expect("last page");
    assert!(last.complete);
    assert_eq!(last.commits.len(), 1);

    // Merge histories page consistently too.
    let (merge_temp, _) = merge_repository();
    let merge_backend = backend::open(merge_temp.path()).expect("open merge repository");
    let merge_full = merge_backend.build_graph().expect("build full merge graph");
    let merge_page = merge_backend.graph_window(0, 2).expect("merge page");
    assert_eq!(
        merge_page
            .commits
            .iter()
            .map(|commit| &commit.id)
            .collect::<Vec<_>>(),
        merge_full
            .commits
            .iter()
            .take(2)
            .map(|commit| &commit.id)
            .collect::<Vec<_>>(),
        "pages must follow the complete graph order"
    );
}

/// Perf harness for the blocking diff load (refresh_diff) and the
/// status/diff-stats refresh. Run explicitly:
/// `cargo test --release --test rebase_actions bench_backend_paths -- --ignored --nocapture`
#[test]
#[ignore = "perf measurement; run with --ignored --nocapture"]
fn bench_backend_paths() {
    use std::time::Instant;

    let repository = TempDir::new().expect("repository");
    let path = repository.path();
    git_ok(path, &["init", "--quiet", "--initial-branch=main"]);
    configure_user(path);

    let big = (0..20_000)
        .map(|i| format!("line {i}\n"))
        .collect::<String>();
    std::fs::write(path.join("big.txt"), &big).unwrap();
    for i in 0..300 {
        std::fs::write(path.join(format!("f{i}.txt")), "a\nb\nc\n").unwrap();
    }
    git_ok(path, &["add", "-A"]);
    git_ok(path, &["commit", "--quiet", "-m", "base"]);

    let big_changed = (0..20_000)
        .map(|i| {
            if i % 3 == 0 {
                format!("changed {i}\n")
            } else {
                format!("line {i}\n")
            }
        })
        .collect::<String>();
    std::fs::write(path.join("big.txt"), &big_changed).unwrap();
    for i in 0..300 {
        std::fs::write(path.join(format!("f{i}.txt")), "a\nB\nc\nD\n").unwrap();
    }

    let backend = backend::open(path).expect("open");
    let entries = backend.status().expect("status");
    let big_path = GitPath::from("big.txt");

    let started = Instant::now();
    let diff = backend
        .diff(&big_path, DiffTarget::Worktree)
        .expect("diff big.txt");
    let diff_ms = started.elapsed().as_secs_f64() * 1000.0;
    let started = Instant::now();
    let width = backend
        .file_line_number_width(&big_path, None)
        .expect("line width");
    let width_ms = started.elapsed().as_secs_f64() * 1000.0;
    println!(
        "BENCH diff big.txt bytes={} diff={diff_ms:.2}ms line_number_width={width_ms:.2}ms (nw={width})",
        diff.len()
    );

    let small_path = GitPath::from("f0.txt");
    let started = Instant::now();
    let _ = backend.diff(&small_path, DiffTarget::Worktree).unwrap();
    let small_ms = started.elapsed().as_secs_f64() * 1000.0;
    let started = Instant::now();
    let _ = backend.file_line_number_width(&small_path, None).unwrap();
    let small_width_ms = started.elapsed().as_secs_f64() * 1000.0;
    println!(
        "BENCH diff f0.txt (4 lines) diff={small_ms:.2}ms line_number_width={small_width_ms:.2}ms"
    );

    for n in [25usize, 100, 300] {
        let subset = &entries[..n.min(entries.len())];
        let started = Instant::now();
        let stats = backend
            .status_diff_stats(subset)
            .expect("status diff stats");
        let stats_ms = started.elapsed().as_secs_f64() * 1000.0;
        let started = Instant::now();
        let hunks = backend.status_hunk_counts(subset).expect("hunk counts");
        let hunks_ms = started.elapsed().as_secs_f64() * 1000.0;
        println!(
            "BENCH refresh entries={n} status_diff_stats={stats_ms:.2}ms ({} stats) hunk_counts={hunks_ms:.2}ms ({} hunks)",
            stats.len(),
            hunks.len(),
        );
    }
}

#[test]
fn status_hunk_counts_match_per_file_counts() {
    let repository = TempDir::new().expect("repository");
    let path = repository.path();
    git_ok(path, &["init", "--quiet", "--initial-branch=main"]);
    configure_user(path);

    let base = (1..=20).map(|i| format!("line {i}\n")).collect::<String>();
    std::fs::write(path.join("a.txt"), &base).unwrap();
    std::fs::write(path.join("b.txt"), "one\ntwo\n").unwrap();
    std::fs::write(path.join("with space.txt"), "alpha\nbeta\n").unwrap();
    git_ok(path, &["add", "-A"]);
    git_ok(path, &["commit", "--quiet", "-m", "base"]);

    // Two separate worktree hunks in a.txt.
    let two_hunks = base
        .replace("line 2\n", "line 2 changed\n")
        .replace("line 18\n", "line 18 changed\n");
    std::fs::write(path.join("a.txt"), two_hunks).unwrap();
    // Staged change in b.txt.
    std::fs::write(path.join("b.txt"), "one\ntwo\nthree\n").unwrap();
    git_ok(path, &["add", "b.txt"]);
    // Worktree change in a path with spaces.
    std::fs::write(path.join("with space.txt"), "alpha\nBETA\n").unwrap();
    // Untracked file.
    std::fs::write(path.join("untracked.txt"), "new\ncontent\n").unwrap();

    let backend = backend::open(path).expect("open");
    let entries = backend.status().expect("status");
    let batched = backend.status_hunk_counts(&entries).expect("batched");
    let batched = batched
        .into_iter()
        .collect::<std::collections::HashMap<_, _>>();

    for entry in &entries {
        let single = backend.diff_hunk_counts(&entry.path).expect("single");
        assert_eq!(
            batched.get(&entry.path).copied(),
            Some(single),
            "hunk counts disagree for {} (batched={:?} single={:?})",
            entry.path.display(),
            batched.get(&entry.path),
            single
        );
    }
    assert_eq!(
        batched.get(&GitPath::from("a.txt")).copied(),
        Some((0, 2)),
        "a.txt should report two unstaged hunks"
    );
    assert_eq!(
        batched.get(&GitPath::from("b.txt")).copied(),
        Some((1, 0)),
        "b.txt should report one staged hunk"
    );
}

#[test]
fn push_tag_publishes_the_tag_to_the_remote() {
    let root = TempDir::new().expect("root");
    let remote = root.path().join("remote.git");
    let local = root.path().join("local");
    git_ok(
        root.path(),
        &["init", "--quiet", "--bare", remote.to_str().unwrap()],
    );
    git_ok(
        root.path(),
        &[
            "clone",
            "--quiet",
            remote.to_str().unwrap(),
            local.to_str().unwrap(),
        ],
    );
    configure_user(&local);
    std::fs::write(local.join("f.txt"), "a\n").unwrap();
    git_ok(&local, &["add", "f.txt"]);
    git_ok(&local, &["commit", "--quiet", "-m", "base"]);
    git_ok(&local, &["tag", "v9"]);

    let backend = backend::open(&local).expect("open");
    backend.push_tag("origin", "v9", 0).expect("push tag");
    assert_eq!(
        git_ok(&remote, &["rev-parse", "refs/tags/v9"]),
        git_ok(&local, &["rev-parse", "HEAD"])
    );
}

#[test]
fn delete_tag_removes_it_locally_and_remotely() {
    let root = TempDir::new().expect("root");
    let remote = root.path().join("remote.git");
    let local = root.path().join("local");
    git_ok(
        root.path(),
        &["init", "--quiet", "--bare", remote.to_str().unwrap()],
    );
    git_ok(
        root.path(),
        &[
            "clone",
            "--quiet",
            remote.to_str().unwrap(),
            local.to_str().unwrap(),
        ],
    );
    configure_user(&local);
    std::fs::write(local.join("f.txt"), "a\n").unwrap();
    git_ok(&local, &["add", "f.txt"]);
    git_ok(&local, &["commit", "--quiet", "-m", "base"]);
    git_ok(&local, &["tag", "v9"]);
    let backend = backend::open(&local).expect("open");
    backend.push_tag("origin", "v9", 0).expect("push tag");

    backend.delete_tag("v9", false).expect("delete local tag");
    assert!(
        !git(&local, &["show-ref", "--verify", "--quiet", "refs/tags/v9"])
            .status
            .success()
    );
    assert!(
        git(
            &remote,
            &["show-ref", "--verify", "--quiet", "refs/tags/v9"]
        )
        .status
        .success(),
        "local deletion should leave the remote tag alone"
    );

    git_ok(&local, &["tag", "v9"]);
    backend.push_tag("origin", "v9", 0).expect("push tag again");
    backend.delete_tag("v9", true).expect("delete tag remotely");
    assert!(
        !git(&local, &["show-ref", "--verify", "--quiet", "refs/tags/v9"])
            .status
            .success()
    );
    assert!(!git(
        &remote,
        &["show-ref", "--verify", "--quiet", "refs/tags/v9"]
    )
    .status
    .success());
}

#[test]
fn rebase_onto_replays_the_current_branch_on_a_new_base() {
    let (temp, target, tip) = repository();
    let path = temp.path();
    git_ok(path, &["checkout", "--quiet", "-b", "feature", &target]);
    std::fs::write(path.join("feature.txt"), "feature\n").unwrap();
    git_ok(path, &["add", "feature.txt"]);
    git_ok(path, &["commit", "--quiet", "-m", "feature work"]);
    let old_feature = git_ok(path, &["rev-parse", "HEAD"]);

    let backend = backend::open(path).expect("open repository");
    let outcome = backend.rebase_onto("main").expect("rebase onto main");
    assert_eq!(outcome, RebaseOutcome::Completed);

    let new_feature = git_ok(path, &["rev-parse", "HEAD"]);
    assert_ne!(old_feature, new_feature);
    assert_eq!(git_ok(path, &["rev-parse", "HEAD~1"]), tip);
    assert_eq!(git_ok(path, &["log", "-1", "--format=%s"]), "feature work");
    assert_eq!(
        git_ok(path, &["symbolic-ref", "--short", "HEAD"]),
        "feature"
    );
}

#[test]
fn rebase_onto_conflict_leaves_the_rebase_in_progress_until_aborted() {
    let (temp, target, _) = repository();
    let path = temp.path();
    git_ok(path, &["checkout", "--quiet", "-b", "feature", &target]);
    std::fs::write(path.join("file.txt"), "feature side\n").unwrap();
    git_ok(path, &["commit", "--quiet", "-am", "feature edit"]);
    git_ok(path, &["checkout", "--quiet", "main"]);
    std::fs::write(path.join("file.txt"), "main side\n").unwrap();
    git_ok(path, &["commit", "--quiet", "-am", "main edit"]);
    git_ok(path, &["checkout", "--quiet", "feature"]);

    let backend = backend::open(path).expect("open repository");
    let error = backend
        .rebase_onto("main")
        .expect_err("expected a conflict");
    assert!(
        error.to_string().contains("rebase"),
        "unexpected error: {error}"
    );
    assert!(backend.rebase_in_progress().unwrap());
    backend.abort_rebase().expect("abort rebase");
    assert!(!backend.rebase_in_progress().unwrap());
    assert_eq!(
        git_ok(path, &["symbolic-ref", "--short", "HEAD"]),
        "feature"
    );
}

#[test]
fn unborn_unstage_preserves_edits_made_after_staging() {
    let repository = common::review_fixture("unborn");
    let backend = backend::open(repository.path()).unwrap();
    backend.unstage(&GitPath::from("file.txt")).unwrap();
    assert!(git_ok(repository.path(), &["ls-files"]).is_empty());
    assert_eq!(
        std::fs::read_to_string(repository.path().join("file.txt")).unwrap(),
        "edited after staging\n"
    );
    assert_eq!(
        git_ok(repository.path(), &["status", "--porcelain"]),
        "?? file.txt"
    );
}

#[test]
fn choosing_a_missing_conflict_stage_resolves_as_deletion() {
    for (scenario, side) in [
        ("modify-delete", ConflictSide::Theirs),
        ("delete-modify", ConflictSide::Ours),
    ] {
        let repository = common::review_fixture(scenario);
        let backend = backend::open(repository.path()).unwrap();
        backend
            .resolve_conflict(&GitPath::from("file.txt"), side)
            .unwrap();
        assert!(!repository.path().join("file.txt").exists());
        assert!(git_ok(repository.path(), &["ls-files", "--unmerged"]).is_empty());
        assert!(git_ok(repository.path(), &["ls-files"]).is_empty());
    }
}

#[test]
fn conflict_file_read_errors_are_not_reported_as_deletion() {
    let repository = common::review_fixture("conflict");
    std::fs::remove_file(repository.path().join("file.txt")).unwrap();
    std::fs::create_dir(repository.path().join("file.txt")).unwrap();
    let backend = backend::open(repository.path()).unwrap();
    assert!(backend
        .conflict_versions(&GitPath::from("file.txt"))
        .is_err());
}

#[test]
fn status_expands_untracked_directories_and_does_not_write_the_index() {
    let repository = common::review_fixture("untracked-directory");
    let path = repository.path();
    git_ok(path, &["config", "status.showUntrackedFiles", "no"]);
    let backend = backend::open(path).unwrap();
    let index = path.join(".git/index");
    // Make the cached stat information stale without changing file contents.
    std::fs::write(path.join("file.txt"), "base\n").unwrap();
    let before = std::fs::read(&index).unwrap();
    let modified = std::fs::metadata(&index).unwrap().modified().unwrap();
    let entries = backend.status().unwrap();
    let paths = entries
        .iter()
        .map(|entry| entry.path.display().into_owned())
        .collect::<Vec<_>>();
    assert_eq!(paths, ["new folder/deeper/file.rs", "new folder/other.txt"]);
    assert_eq!(
        std::fs::read(&index).unwrap(),
        before,
        "reading status must not rewrite the index"
    );
    assert_eq!(
        std::fs::metadata(&index).unwrap().modified().unwrap(),
        modified
    );
    let stats = backend.status_diff_stats(&entries).unwrap();
    assert!(stats
        .iter()
        .any(|stat| stat.path == "new folder/deeper/file.rs" && !stat.staged && stat.added == 2));
    let diff = backend
        .diff(
            &GitPath::from("new folder/deeper/file.rs"),
            DiffTarget::Worktree,
        )
        .unwrap();
    assert!(diff.contains("+nested file"));
}

fn renamed_file_repository(edited: bool) -> TempDir {
    let repository = tempfile::tempdir().unwrap();
    let path = repository.path();
    git_ok(path, &["init", "--quiet", "--initial-branch=main"]);
    configure_user(path);
    let text = (0..30)
        .map(|n| format!("original line {n}\n"))
        .collect::<String>();
    std::fs::write(path.join("old name.txt"), &text).unwrap();
    git_ok(path, &["add", "."]);
    git_ok(path, &["commit", "--quiet", "-m", "base"]);
    git_ok(path, &["mv", "old name.txt", "new name.txt"]);
    if edited {
        std::fs::write(
            path.join("new name.txt"),
            text.replace("original line 10\n", "edited line 10\n"),
        )
        .unwrap();
        git_ok(path, &["add", "."]);
    }
    // Our explicit detection must also work when the user's config disables it.
    git_ok(path, &["config", "diff.renames", "false"]);
    git_ok(path, &["config", "status.renames", "false"]);
    repository
}

#[test]
fn renamed_files_preserve_identity_and_only_count_content_edits() {
    for edited in [false, true] {
        let repository = renamed_file_repository(edited);
        let path = repository.path();
        let backend = backend::open(path).unwrap();
        let new_path = GitPath::from("new name.txt");
        let status = backend.status().unwrap();
        assert_eq!(status.len(), 1);
        assert_eq!(status[0].index, 'R');
        assert_eq!(status[0].path, new_path);
        assert_eq!(status[0].original_path, Some(GitPath::from("old name.txt")));
        let expected = if edited { (1, 1) } else { (0, 0) };
        assert_eq!(backend.diff_stats(&new_path, true).unwrap(), expected);
        let stats = backend.status_diff_stats(&status).unwrap();
        assert_eq!(stats.len(), 2);
        let staged = stats.iter().find(|stat| stat.staged).unwrap();
        assert_eq!((staged.added, staged.removed), expected);
        let unstaged = stats.iter().find(|stat| !stat.staged).unwrap();
        assert_eq!((unstaged.added, unstaged.removed), (0, 0));
        assert_eq!(
            backend.diff_hunk_counts(&new_path).unwrap(),
            (usize::from(edited), 0)
        );
        assert_eq!(
            backend.status_hunk_counts(&status).unwrap()[0].1,
            (usize::from(edited), 0)
        );
        let diff = backend.diff(&new_path, DiffTarget::Index).unwrap();
        assert_eq!(
            backend.diff_entry(&status[0], DiffTarget::Index).unwrap(),
            diff
        );
        assert!(diff.contains("rename from old name.txt"), "{diff}");
        assert_eq!(diff.contains("@@"), edited);
        git_ok(path, &["commit", "--quiet", "-m", "rename"]);
        let commit = git_ok(path, &["rev-parse", "HEAD"]);
        let files = backend.commit_files(&commit).unwrap();
        assert_eq!(files, status);
        assert_eq!(
            backend.commit_diff_stats(&commit).unwrap(),
            vec![(new_path.clone(), expected.0, expected.1)]
        );
        let diff = backend.commit_diff(&commit, &new_path).unwrap();
        assert!(diff.contains("rename to new name.txt"), "{diff}");
        assert_eq!(diff.contains("@@"), edited);
    }
}

#[test]
fn unstaging_a_rename_restores_both_index_paths_and_keeps_working_content() {
    let repository = renamed_file_repository(true);
    let path = repository.path();
    let backend = backend::open(path).unwrap();
    let content = std::fs::read(path.join("new name.txt")).unwrap();
    backend.unstage(&GitPath::from("new name.txt")).unwrap();
    assert!(git_ok(path, &["diff", "--cached", "--name-only"]).is_empty());
    assert_eq!(std::fs::read(path.join("new name.txt")).unwrap(), content);
    assert!(!path.join("old name.txt").exists());
}

#[test]
fn partial_unstaging_of_a_rename_keeps_the_rename_staged() {
    let repository = renamed_file_repository(true);
    let path = repository.path();
    let backend = backend::open(path).unwrap();
    let new_path = GitPath::from("new name.txt");
    let content = std::fs::read(path.join("new name.txt")).unwrap();
    backend.apply_hunk(&new_path, DiffTarget::Index, 0).unwrap();
    let status = backend.status().unwrap();
    assert_eq!(status.len(), 1);
    assert_eq!((status[0].index, status[0].worktree), ('R', 'M'));
    assert_eq!(backend.diff_stats(&new_path, true).unwrap(), (0, 0));
    assert_eq!(backend.diff_stats(&new_path, false).unwrap(), (1, 1));
    assert_eq!(std::fs::read(path.join("new name.txt")).unwrap(), content);
}

#[test]
fn renamed_paths_with_tabs_newlines_and_pathspec_characters_keep_accurate_diffs() {
    for line_mode in [false, true] {
        let repository = renamed_file_repository(true);
        let path = repository.path();
        let destination = "literal[1]\tnew\n.txt";
        git_ok(path, &["mv", "new name.txt", destination]);
        let backend = backend::open(path).unwrap();
        let new_path = GitPath::from(destination);
        let entries = backend.status().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, new_path);
        assert_eq!(backend.diff_stats(&new_path, true).unwrap(), (1, 1));
        assert_eq!(backend.status_hunk_counts(&entries).unwrap()[0].1, (1, 0));
        if line_mode {
            backend
                .apply_diff_line(
                    &new_path,
                    DiffTarget::Index,
                    &DiffLineSelection {
                        old_line: Some(11),
                        new_line: None,
                        text: "-original line 10".into(),
                    },
                )
                .unwrap();
            assert_eq!(backend.diff_stats(&new_path, true).unwrap(), (1, 0));
        } else {
            backend.apply_hunk(&new_path, DiffTarget::Index, 0).unwrap();
            assert_eq!(backend.diff_stats(&new_path, true).unwrap(), (0, 0));
        }
        assert_eq!(backend.status().unwrap()[0].index, 'R');
        assert!(path.join(destination).is_file());
        assert!(!path.join("old name.txt").exists());
    }
}

#[test]
fn merge_commit_rename_is_compared_with_the_first_parent() {
    let repository = renamed_file_repository(true);
    let path = repository.path();
    git_ok(path, &["checkout", "-b", "side"]);
    git_ok(path, &["commit", "--quiet", "-m", "rename on side"]);
    git_ok(path, &["checkout", "main"]);
    std::fs::write(path.join("main-only.txt"), "main\n").unwrap();
    git_ok(path, &["add", "."]);
    git_ok(path, &["commit", "--quiet", "-m", "main work"]);
    git_ok(path, &["merge", "--no-ff", "side", "-m", "merge rename"]);
    let commit = git_ok(path, &["rev-parse", "HEAD"]);
    let backend = backend::open(path).unwrap();
    let files = backend.commit_files(&commit).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, "new name.txt");
    assert_eq!(files[0].original_path, Some(GitPath::from("old name.txt")));
    assert_eq!(
        backend.commit_diff_stats(&commit).unwrap(),
        vec![(GitPath::from("new name.txt"), 1, 1)]
    );
    let diff = backend.commit_diff(&commit, &files[0].path).unwrap();
    assert!(diff.contains("rename from old name.txt"), "{diff}");
    assert!(diff.contains("+edited line 10"), "{diff}");
}

#[test]
fn autosquash_fixup_rewrites_the_target_and_preserves_tip_content() {
    for root_target in [false, true] {
        let (repo, target, _) = repository();
        let path = repo.path();
        let target = if root_target {
            git_ok(path, &["rev-list", "--max-parents=0", "HEAD"])
        } else {
            target
        };
        std::fs::write(path.join("fixup.txt"), "staged correction\n").unwrap();
        git_ok(path, &["add", "fixup.txt"]);
        let backend = backend::open(path).unwrap();
        let plan = backend.prepare_autosquash(&target, true).unwrap();
        assert_eq!(plan.staged_files, 1);
        assert_eq!(
            backend.execute_autosquash(&plan).unwrap(),
            RebaseOutcome::Completed
        );
        assert_eq!(git_ok(path, &["rev-list", "--count", "HEAD"]), "3");
        assert_eq!(
            std::fs::read_to_string(path.join("file.txt")).unwrap(),
            "tip\n"
        );
        assert_eq!(
            git_ok(
                path,
                &[
                    "show",
                    if root_target {
                        "HEAD~2:fixup.txt"
                    } else {
                        "HEAD~1:fixup.txt"
                    }
                ]
            ),
            "staged correction"
        );
        assert!(!backend.rebase_in_progress().unwrap());
    }
}

#[test]
fn autosquash_existing_fixups_and_merge_topology_are_preserved() {
    let (repo, merge) = merge_repository();
    let path = repo.path();
    let target = git_ok(path, &["rev-parse", &format!("{merge}^1")]);
    let backend = backend::open(path).unwrap();
    std::fs::write(path.join("correction.txt"), "correction\n").unwrap();
    git_ok(path, &["add", "."]);
    backend.commit("", "", false, Some(&target)).unwrap();
    let plan = backend.prepare_autosquash(&target, false).unwrap();
    backend.execute_autosquash(&plan).unwrap();
    assert_eq!(
        git_ok(path, &["rev-list", "--count", "--merges", "HEAD"]),
        "1"
    );
    assert_eq!(
        std::fs::read_to_string(path.join("correction.txt")).unwrap(),
        "correction\n"
    );
    assert!(!git_ok(path, &["log", "--format=%s"]).contains("fixup!"));
    assert!(backend.prepare_autosquash(&target, false).is_err());
}

#[test]
fn autosquash_rejects_stale_confirmation_without_creating_a_commit() {
    let (repo, target, head) = repository();
    let path = repo.path();
    let backend = backend::open(path).unwrap();
    std::fs::write(path.join("fixup.txt"), "one\n").unwrap();
    git_ok(path, &["add", "."]);
    let plan = backend.prepare_autosquash(&target, true).unwrap();
    std::fs::write(path.join("fixup.txt"), "two\n").unwrap();
    git_ok(path, &["add", "."]);
    assert!(backend.execute_autosquash(&plan).is_err());
    assert_eq!(git_ok(path, &["rev-parse", "HEAD"]), head);
    assert!(!backend.rebase_in_progress().unwrap());
}

#[test]
fn conflict_resolution_undo_restores_stages_and_refuses_external_edits() {
    let repo = conflicted_repository();
    let path = repo.path();
    let backend = backend::open(path).unwrap();
    let file = GitPath::from("file.txt");
    let before = backend.conflict_checkpoint(&file).unwrap();
    backend
        .resolve_conflict(&file, ConflictSide::Theirs)
        .unwrap();
    let after = backend.conflict_checkpoint(&file).unwrap();
    assert!(git_ok(path, &["ls-files", "-u"]).is_empty());
    backend
        .restore_conflict_checkpoint(&before, &after)
        .unwrap();
    assert_eq!(backend.conflict_checkpoint(&file).unwrap(), before);
    backend.resolve_conflict(&file, ConflictSide::Ours).unwrap();
    let after = backend.conflict_checkpoint(&file).unwrap();
    std::fs::write(path.join("file.txt"), "external edit\n").unwrap();
    assert!(backend
        .restore_conflict_checkpoint(&before, &after)
        .is_err());
    assert_eq!(
        std::fs::read_to_string(path.join("file.txt")).unwrap(),
        "external edit\n"
    );
}

#[test]
fn background_fetch_updates_and_prunes_without_changing_head_or_weakening_a_lease() {
    let (repo, _, _) = repository();
    let path = repo.path();
    let remote_dir = tempfile::tempdir().unwrap();
    let remote = remote_dir.path().join("remote.git");
    git_ok(
        path,
        &["clone", "--quiet", "--bare", ".", remote.to_str().unwrap()],
    );
    git_ok(path, &["remote", "add", "origin", remote.to_str().unwrap()]);
    let backend = backend::open(path).unwrap();
    backend.fetch("origin").unwrap();
    let expected = backend.remote_branch_tip("origin", "main").unwrap();
    let head = git_ok(path, &["rev-parse", "HEAD"]);
    git_ok(path, &["branch", "gone"]);
    git_ok(path, &["push", "origin", "gone"]);
    backend.fetch("origin").unwrap();
    let peer = remote_dir.path().join("peer");
    git_ok(
        path,
        &[
            "clone",
            "--quiet",
            remote.to_str().unwrap(),
            peer.to_str().unwrap(),
        ],
    );
    configure_peer(&peer);
    std::fs::write(peer.join("peer.txt"), "peer\n").unwrap();
    git_ok(&peer, &["add", "."]);
    git_ok(&peer, &["commit", "--quiet", "-m", "peer"]);
    git_ok(&peer, &["push", "origin", "main"]);
    git_ok(&peer, &["push", "origin", "--delete", "gone"]);
    let peer_head = git_ok(&peer, &["rev-parse", "HEAD"]);
    git_ok(path, &["remote", "add", "skipped", "/does/not/exist"]);
    git_ok(path, &["config", "remote.skipped.skipFetchAll", "true"]);
    let cancel = std::sync::atomic::AtomicBool::new(false);
    assert_eq!(backend.fetch_background(&cancel).unwrap(), 1);
    assert_eq!(git_ok(path, &["rev-parse", "HEAD"]), head);
    assert_eq!(
        backend.remote_branch_tip("origin", "main").unwrap(),
        Some(peer_head.clone())
    );
    assert!(
        !git(path, &["show-ref", "--verify", "refs/remotes/origin/gone"])
            .status
            .success()
    );
    assert!(backend
        .push_with_lease("origin", "main", expected.as_deref())
        .is_err());
    assert_eq!(
        git_ok(&peer, &["ls-remote", "origin", "refs/heads/main"])
            .split_whitespace()
            .next(),
        Some(peer_head.as_str())
    );
    assert_eq!(
        backend.auto_fetch_interval().unwrap(),
        Some(std::time::Duration::from_secs(120))
    );
    git_ok(path, &["config", "figit.fetchInterval", "17"]);
    assert_eq!(
        backend.auto_fetch_interval().unwrap(),
        Some(std::time::Duration::from_secs(17))
    );
    git_ok(path, &["config", "figit.autoFetch", "false"]);
    assert_eq!(backend.auto_fetch_interval().unwrap(), None);
}

#[test]
fn autosquash_conflicts_leave_a_recoverable_fixup_and_can_be_aborted() {
    let (repo, target, old_head) = repository();
    let path = repo.path();
    std::fs::write(path.join("file.txt"), "correction based on tip\n").unwrap();
    git_ok(path, &["add", "file.txt"]);
    let backend = backend::open(path).unwrap();
    let plan = backend.prepare_autosquash(&target, true).unwrap();
    assert!(backend.execute_autosquash(&plan).is_err());
    assert!(backend.rebase_in_progress().unwrap());
    assert!(!git_ok(path, &["ls-files", "-u"]).is_empty());
    backend.abort_rebase().unwrap();
    assert!(!backend.rebase_in_progress().unwrap());
    assert_ne!(git_ok(path, &["rev-parse", "HEAD"]), old_head);
    assert!(git_ok(path, &["log", "-1", "--format=%s"]).starts_with("fixup! target commit"));
    assert_eq!(
        std::fs::read_to_string(path.join("file.txt")).unwrap(),
        "correction based on tip\n"
    );
}

#[test]
fn background_fetch_can_be_cancelled_before_a_foreground_operation() {
    use std::os::unix::fs::PermissionsExt;
    let (repo, _, _) = repository();
    let path = repo.path();
    let script = path.join("slow-upload-pack");
    std::fs::write(&script, "#!/bin/sh\nsleep 30\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    git_ok(path, &["remote", "add", "origin", "."]);
    git_ok(
        path,
        &[
            "config",
            "remote.origin.uploadpack",
            script.to_str().unwrap(),
        ],
    );
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let signal = cancel.clone();
    let thread = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(150));
        signal.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    let start = std::time::Instant::now();
    assert!(backend::open(path)
        .unwrap()
        .fetch_background(&cancel)
        .is_err());
    thread.join().unwrap();
    assert!(start.elapsed() < std::time::Duration::from_secs(3));
}

#[test]
fn first_branch_push_sets_upstream_for_subsequent_cli_pushes_in_all_modes() {
    for mode in [0, 1, 2] {
        let (repo, _, _) = repository();
        let path = repo.path();
        let remote_dir = tempfile::tempdir().unwrap();
        git_ok(
            remote_dir.path(),
            &["init", "--quiet", "--bare", "--initial-branch=main"],
        );
        git_ok(
            path,
            &[
                "remote",
                "add",
                "origin",
                remote_dir.path().to_str().unwrap(),
            ],
        );
        git_ok(path, &["checkout", "-b", "ago/bison-update"]);
        let backend = backend::open(path).unwrap();
        backend.push("origin", "ago/bison-update", mode).unwrap();
        assert_eq!(
            git_ok(path, &["config", "branch.ago/bison-update.remote"]),
            "origin"
        );
        assert_eq!(
            git_ok(path, &["config", "branch.ago/bison-update.merge"]),
            "refs/heads/ago/bison-update"
        );
        assert_eq!(
            git_ok(path, &["rev-parse", "--abbrev-ref", "@{upstream}"]),
            "origin/ago/bison-update"
        );
        git_ok(path, &["push"]);
    }
}

#[test]
fn pushing_an_already_published_branch_repairs_missing_tracking() {
    let (repo, _, _) = repository();
    let path = repo.path();
    let remote_dir = tempfile::tempdir().unwrap();
    git_ok(
        remote_dir.path(),
        &["init", "--quiet", "--bare", "--initial-branch=main"],
    );
    git_ok(
        path,
        &[
            "remote",
            "add",
            "origin",
            remote_dir.path().to_str().unwrap(),
        ],
    );
    git_ok(path, &["checkout", "-b", "topic"]);
    git_ok(path, &["push", "origin", "topic"]);
    assert!(!git(path, &["config", "--get", "branch.topic.remote"])
        .status
        .success());
    backend::open(path)
        .unwrap()
        .push("origin", "topic", 0)
        .unwrap();
    assert_eq!(
        git_ok(path, &["rev-parse", "--abbrev-ref", "@{upstream}"]),
        "origin/topic"
    );
    git_ok(path, &["push"]);
}

#[test]
fn pushing_to_another_remote_preserves_the_existing_upstream() {
    let (repo, _, _) = repository();
    let path = repo.path();
    let origin = tempfile::tempdir().unwrap();
    let backup = tempfile::tempdir().unwrap();
    for (name, directory) in [("origin", origin.path()), ("backup", backup.path())] {
        git_ok(
            directory,
            &["init", "--quiet", "--bare", "--initial-branch=main"],
        );
        git_ok(path, &["remote", "add", name, directory.to_str().unwrap()]);
    }
    git_ok(path, &["push", "--set-upstream", "origin", "main"]);
    backend::open(path)
        .unwrap()
        .push("backup", "main", 0)
        .unwrap();
    assert_eq!(git_ok(path, &["config", "branch.main.remote"]), "origin");
    assert_eq!(
        git_ok(path, &["config", "branch.main.merge"]),
        "refs/heads/main"
    );
}

#[test]
fn remote_head_alias_does_not_duplicate_branch_pills_or_rename_other_refs() {
    let (repo, _, head) = repository();
    let path = repo.path();
    git_ok(path, &["branch", "-m", "local-main"]);
    git_ok(path, &["update-ref", "refs/remotes/origin/main", &head]);
    git_ok(
        path,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
    git_ok(
        path,
        &[
            "symbolic-ref",
            "refs/remotes/origin/stable",
            "refs/remotes/origin/main",
        ],
    );
    git_ok(path, &["tag", "-a", "release-tag", "-m", "annotated tag"]);
    for packed in [false, true] {
        if packed {
            git_ok(path, &["pack-refs", "--all"]);
        }
        let graph = backend::open(path).unwrap().build_graph().unwrap();
        let labels = graph
            .refs
            .iter()
            .filter(|reference| reference.id == head)
            .map(|reference| reference.name.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            labels.iter().filter(|name| **name == "origin/main").count(),
            1
        );
        assert_eq!(
            labels
                .iter()
                .filter(|name| **name == "origin/stable")
                .count(),
            1
        );
        assert!(!labels.contains(&"origin/HEAD"));
        assert!(labels.contains(&"local-main"));
        assert!(labels.contains(&"release-tag"));
        let pills = graph.display_refs(&head);
        assert_eq!(
            pills
                .iter()
                .filter(|pill| pill.name == "origin/main")
                .count(),
            1
        );
    }
}

#[test]
fn create_and_checkout_branch_is_atomic_when_checkout_is_blocked() {
    let (temp, target, _) = repository();
    let path = temp.path();
    let backend = backend::open(path).unwrap();
    std::fs::write(path.join("file.txt"), "uncommitted work\n").unwrap();
    assert!(backend.checkout_new_branch("blocked", &target).is_err());
    assert!(!git(path, &["show-ref", "--verify", "refs/heads/blocked"])
        .status
        .success());
    assert_eq!(git_ok(path, &["branch", "--show-current"]), "main");
    assert_eq!(
        std::fs::read_to_string(path.join("file.txt")).unwrap(),
        "uncommitted work\n"
    );
    backend
        .checkout_new_branch("feature/dirty", "HEAD")
        .unwrap();
    assert_eq!(git_ok(path, &["branch", "--show-current"]), "feature/dirty");
    assert_eq!(
        std::fs::read_to_string(path.join("file.txt")).unwrap(),
        "uncommitted work\n"
    );
}
