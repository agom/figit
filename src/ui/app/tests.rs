use super::conflict_model::fit_to_cells;
use super::diff::*;
use super::diff_view::MAX_RENDERED_DIFF_LINES;
use super::text::*;
use super::update::UpdateAvailability;
use super::watch::watch_event_changes_state;
use super::*;
use crate::core::model::{BranchTracking, Commit, RefKind, RefLabel, StatusEntry};
use crossterm::event;
use ratatui::backend::TestBackend;
use ratatui::Terminal;

#[test]
fn help_overlay_opens_and_closes() {
    let mut app = App::new(synthetic_graph(), Vec::new(), None);
    app.handle_key(KeyEvent::from(KeyCode::Char('?')));
    assert!(app.help_popup, "? should open the help overlay");
    // Navigation scrolls instead of moving the graph selection.
    app.handle_key(KeyEvent::from(KeyCode::Down));
    assert_eq!(app.help_scroll, 1);
    assert!(!app.handle_key(KeyEvent::from(KeyCode::Esc)));
    assert!(!app.help_popup, "Esc should close the help overlay");
}

#[test]
fn search_arrows_skip_unmatched_commits_and_wrap_until_search_is_closed() {
    let mut graph = synthetic_graph();
    graph.commits[0].summary = "matching tip".into();
    graph.commits[3].summary = "matching root".into();
    let mut app = App::new(graph, Vec::new(), None);
    app.handle_key(KeyEvent::from(KeyCode::Char('/')));
    for character in "matching".chars() {
        app.handle_key(KeyEvent::from(KeyCode::Char(character)));
    }
    assert!(app
        .status_line()
        .to_string()
        .starts_with("Search loaded commits: matching"));
    assert!(!app.status_line().to_string().contains("Search /"));
    app.handle_key(KeyEvent::from(KeyCode::Enter));
    assert_eq!(app.selected_commit_id().as_deref(), Some("m"));
    assert!(app.status_line().to_string().contains("↑/↓ result"));
    for (key, expected) in [
        (KeyCode::Down, "b"),
        (KeyCode::Down, "m"),
        (KeyCode::Up, "b"),
        (KeyCode::Up, "m"),
    ] {
        app.handle_key(KeyEvent::from(key));
        assert_eq!(app.selected_commit_id().as_deref(), Some(expected));
        assert!(app.search_popup.is_some());
    }
    // Re-selecting a result with Enter must not leave search mode.
    app.handle_key(KeyEvent::from(KeyCode::Enter));
    app.handle_key(KeyEvent::from(KeyCode::Down));
    assert_eq!(app.selected_commit_id().as_deref(), Some("b"));
    app.handle_key(KeyEvent::from(KeyCode::Esc));
    app.handle_key(KeyEvent::from(KeyCode::Up));
    assert_eq!(app.selected_commit_id().as_deref(), Some("r"));
}

#[test]
fn empty_search_results_do_not_fall_through_to_commit_navigation() {
    let mut app = App::new(synthetic_graph(), Vec::new(), None);
    app.open_search_popup();
    for character in "no/such/commit".chars() {
        app.handle_key(KeyEvent::from(KeyCode::Char(character)));
    }
    assert!(app
        .status_line()
        .to_string()
        .starts_with("Search loaded commits: no/such/commit"));
    app.handle_key(KeyEvent::from(KeyCode::Enter));
    assert!(app.status_line().to_string().contains("0 matches"));
    let selected = app.selected_commit_id();
    for key in [KeyCode::Down, KeyCode::Up] {
        app.handle_key(KeyEvent::from(key));
        assert_eq!(app.selected_commit_id(), selected);
    }
    app.handle_key(KeyEvent::from(KeyCode::Char('/')));
    assert!(!app.search_popup.as_ref().unwrap().searched);
    assert!(app.search_popup.as_ref().unwrap().query.is_empty());
}

#[test]
fn update_notifications_offer_install_and_restart() {
    let mut app = App::new(synthetic_graph(), Vec::new(), None);
    app.update_tx
        .send(UpdateEvent::Check {
            manual: false,
            result: Ok(UpdateAvailability::Available("0.2.0".into())),
        })
        .unwrap();
    app.poll_update();
    assert_eq!(app.update_status, UpdateStatus::Available("0.2.0".into()));
    assert!(app.status_line().to_string().contains("U install"));

    app.update_tx.send(UpdateEvent::Install(Ok(true))).unwrap();
    app.poll_update();
    assert_eq!(app.update_status, UpdateStatus::RestartRequired);
    assert!(app.status_line().to_string().contains("quit and relaunch"));
}

#[test]
fn stale_history_page_does_not_modify_a_reloaded_graph() {
    let mut app = App::new(synthetic_graph(), Vec::new(), None);
    let original_commits = app.graph.commits.clone();
    app.graph_generation = 2;
    app.graph_page_in_progress = true;
    app.graph_page_tx
        .send(GraphPageCompletion {
            skip: original_commits.len(),
            generation: 1,
            result: Ok(GraphWindow {
                commits: vec![c("stale", &[], "stale page", 0)],
                refs: Vec::new(),
                branch_tracking: Vec::new(),
                head_id: None,
                head_name: None,
                complete: false,
            }),
        })
        .unwrap();

    app.poll_graph_page();

    assert_eq!(app.graph.commits, original_commits);
    assert!(app.graph_page_in_progress);
}

#[test]
fn large_diffs_are_truncated_until_explicitly_loaded() {
    let mut app = App::new(GraphModel::default(), Vec::new(), None);
    let mut diff = String::from("@@ -1,1 +1,1 @@\n");
    for index in 0..(MAX_RENDERED_DIFF_LINES + 500) {
        diff.push_str(&format!("+line {index}\n"));
    }
    let total = diff.lines().count();

    app.apply_diff_text(diff.clone());
    assert_eq!(
        app.diff_truncated,
        Some((MAX_RENDERED_DIFF_LINES, total)),
        "an oversized diff should be capped with a notice"
    );
    assert!(
        app.diff_lines.len() <= MAX_RENDERED_DIFF_LINES,
        "truncated rendering must not parse the whole diff"
    );

    app.diff_full = true;
    app.apply_diff_text(diff);
    assert!(
        app.diff_truncated.is_none(),
        "loading the full diff clears the notice"
    );
    assert!(app.diff_lines.len() > MAX_RENDERED_DIFF_LINES);
}

#[test]
fn watcher_treats_lockfile_writes_as_state_changes() {
    let mut lock_event =
        notify::Event::new(notify::EventKind::Create(notify::event::CreateKind::File));
    lock_event
        .paths
        .push(PathBuf::from("/repo/.git/index.lock"));
    assert!(watch_event_changes_state(&lock_event));

    let access_event =
        notify::Event::new(notify::EventKind::Access(notify::event::AccessKind::Read));
    assert!(!watch_event_changes_state(&access_event));
}

#[test]
fn contextual_hints_fit_and_keep_navigation_discoverable() {
    let mut app = App::new(synthetic_graph(), Vec::new(), None);
    for focus in [Focus::Graph, Focus::Status, Focus::Diff, Focus::Details] {
        app.focus = focus;
        for width in 60..140 {
            let hints = app.context_hints(width);
            assert!(hints.width() <= width);
            assert!(hints.to_string().contains("? help"));
            assert!(hints.to_string().contains("z maximize"));
        }
    }
}

fn shortcut_test_app() -> App {
    let mut app = App::new(
        synthetic_graph(),
        vec![
            StatusEntry {
                original_path: None,
                path: "work.txt".into(),
                index: ' ',
                worktree: 'M',
            },
            StatusEntry {
                original_path: None,
                path: "index.txt".into(),
                index: 'M',
                worktree: ' ',
            },
        ],
        None,
    );
    app.diff_path = Some("work.txt".into());
    app.set_diff_lines(parse_diff("@@ -1 +1 @@\n-old\n+new\n"));
    app
}

#[test]
fn panel_hints_toggle_is_session_local_and_respects_modal_input() {
    let mut app = shortcut_test_app();
    assert!(app.panel_hints_visible);
    for modifiers in [KeyModifiers::NONE, KeyModifiers::SHIFT] {
        app.handle_key(KeyEvent::new(KeyCode::Char('H'), modifiers));
    }
    assert!(app.panel_hints_visible);
    app.handle_key(KeyEvent::new(KeyCode::Char('H'), KeyModifiers::CONTROL));
    assert!(app.panel_hints_visible);

    app.commit_dialog.set_open(true);
    app.commit_field = CommitField::Title;
    app.handle_key(KeyEvent::from(KeyCode::Char('H')));
    assert_eq!(app.commit_dialog.title, "H");
    assert!(app.panel_hints_visible);
    assert!(app.panel_actions().is_empty());
    app.commit_dialog.set_open(false);
    app.help_popup = true;
    app.handle_key(KeyEvent::from(KeyCode::Char('H')));
    assert!(app.panel_hints_visible);
    assert!(app.panel_actions().is_empty());
    app.help_popup = false;
    app.handle_key(KeyEvent::from(KeyCode::Char('H')));
    assert!(app.panel_actions().is_empty());
    assert!(app.context_hints(120).to_string().contains("H hints"));
    assert!(shortcut_test_app().panel_hints_visible);
}

#[test]
fn panel_hints_describe_available_file_and_diff_actions() {
    let mut app = shortcut_test_app();
    assert_eq!(
        app.panel_actions(),
        vec![
            ("Space", "stage file"),
            ("x", "discard file"),
            ("h", "hunks")
        ]
    );
    app.status_section = StatusSection::Staged;
    app.ensure_status_selection();
    assert_eq!(
        app.panel_actions()[..2],
        [("Space", "unstage file"), ("c", "commit")]
    );

    app.status_section = StatusSection::Unstaged;
    app.ensure_status_selection();
    app.focus = Focus::Diff;
    assert!(app.panel_actions().contains(&("Space", "stage file")));
    app.set_diff_lines(parse_diff("@@ -1 +1 @@\n-old\n+new\n"));
    app.toggle_hunk_mode();
    assert!(app.panel_actions().contains(&("Space", "stage hunk")));
    app.focus = Focus::Status;
    assert_eq!(app.panel_actions()[0], ("F", "stage file"));
    app.focus = Focus::Diff;
    app.toggle_line_mode();
    assert!(app.panel_actions().contains(&("Space", "stage line")));
    assert!(app.panel_actions().contains(&("f", "file")));
    app.diff_target = DiffTarget::Index;
    assert!(app.panel_actions().contains(&("Space", "unstage line")));

    app.historical_commit = Some("m".into());
    assert!(!app
        .panel_actions()
        .iter()
        .any(|(_, description)| description.contains("stage")));
    app.line_mode = false;
    app.hunk_mode = false;
    assert!(app.panel_actions().contains(&("v", "view")));
    app.focus = Focus::Status;
    assert!(app.panel_actions().is_empty());
    app.focus = Focus::Details;
    assert!(app.panel_actions().is_empty());

    app.focus = Focus::Graph;
    app.selected_graph = 0; // Local Changes has no checkout action.
    app.historical_commit = None;
    assert!(!app
        .panel_actions()
        .iter()
        .any(|(_, description)| *description == "checkout"));
    assert_eq!(app.panel_actions(), vec![("F", "fetch"), ("/", "search")]);
    app.selected_graph = 1; // main
    assert_eq!(
        app.panel_actions(),
        vec![
            ("F", "fetch"),
            ("p", "pull"),
            ("Enter", "checkout"),
            ("/", "search")
        ]
    );
    app.selected_graph = 2; // commit without a branch
    assert!(app.panel_actions().contains(&("c", "checkout")));
    assert!(app.panel_actions().contains(&("P", "cherry-pick")));
    app.handle_key(KeyEvent::from(KeyCode::Char('p')));
    assert!(app.graph_action.is_none());
    app.handle_key(KeyEvent::from(KeyCode::Char('P')));
    assert_eq!(app.graph_action, Some(GraphAction::CherryPick));
    app.handle_key(KeyEvent::from(KeyCode::Esc));
    assert!(!app
        .panel_actions()
        .iter()
        .any(|(_, description)| *description == "pull"));
}

#[test]
fn full_file_context_is_available_in_the_diff_commands_and_persists() {
    let mut app = shortcut_test_app();
    app.focus = Focus::Diff;
    let command = app
        .panel_commands()
        .into_iter()
        .find(|command| command.id == CommandId::FullFileContext)
        .expect("diff panel should offer full-file context");
    assert_eq!(command.key, "C");

    app.handle_key(KeyEvent::from(KeyCode::Char('C')));
    assert!(app.full_file_context);
    app.selected_status = 1;
    app.refresh_diff();
    assert!(
        app.full_file_context,
        "context preference should persist by file"
    );
}

#[test]
fn diff_panel_title_shows_the_full_context_shortcut() {
    let mut app = shortcut_test_app();
    app.focus = Focus::Diff;
    app.maximized = true;
    let screen = render_full_app(&mut app, 100, 12);
    assert!(screen.contains("Diff · C context"));
}

#[test]
fn diff_selection_modes_use_jk_and_arrows_without_shortcut_collisions() {
    let mut app = shortcut_test_app();
    app.focus = Focus::Diff;
    app.set_diff_lines(parse_diff(
        "@@ -1 +1 @@\n-old one\n+new one\n@@ -20 +20 @@\n-old two\n+new two\n",
    ));
    app.toggle_hunk_mode();
    assert_eq!(app.selected_diff_hunk, 0);
    app.handle_key(KeyEvent::from(KeyCode::Char('j')));
    assert_eq!(app.selected_diff_hunk, 1, "j advances the selected hunk");
    app.handle_key(KeyEvent::from(KeyCode::Up));
    assert_eq!(app.selected_diff_hunk, 0, "Up returns to the previous hunk");

    app.toggle_hunk_mode();
    app.set_diff_lines(parse_diff(
        "@@ -1,3 +1,3 @@\n-old one\n+new one\n-old two\n+new two\n",
    ));
    app.toggle_line_mode();
    let first = app.selected_diff_line;
    app.handle_key(KeyEvent::from(KeyCode::Char('j')));
    assert_ne!(
        app.selected_diff_line, first,
        "j advances the selected line"
    );
    let second = app.selected_diff_line;
    app.handle_key(KeyEvent::from(KeyCode::Down));
    assert_ne!(
        app.selected_diff_line, second,
        "Down advances the selected line"
    );
}

#[test]
fn panel_hints_omit_unavailable_actions_and_prioritize_truncated_diffs() {
    let mut app = shortcut_test_app();
    app.focus = Focus::Diff;
    app.diff_truncated = Some((20_000, 30_000));
    assert_eq!(
        &app.panel_actions()[..4],
        &[
            ("f", "file"),
            ("h", "hunk"),
            ("l", "line"),
            ("L", "load full diff")
        ]
    );
    app.remote_operation = Some(RemoteOperation::Fetch("origin".into()));
    assert_eq!(app.panel_actions(), vec![("[/]", "hunk")]);
    app.remote_operation = None;
    app.details_loading = true;
    assert!(app.panel_actions().is_empty());
    app.details_loading = false;
    app.diff_path = None;
    assert!(app.panel_actions().is_empty());
    app.focus = Focus::Status;
    app.status.clear();
    app.refresh_status_indices();
    assert!(app.panel_actions().is_empty());
    app.loading = true;
    app.focus = Focus::Graph;
    assert!(app.panel_actions().is_empty());
}

#[test]
fn panel_hints_preserve_content_geometry_and_only_change_the_focused_border() {
    for (width, height) in [(120, 40), (80, 24), (24, 8)] {
        for (graph_visible, maximized) in [(true, false), (false, false), (true, true)] {
            for focus in [Focus::Status, Focus::Graph, Focus::Diff, Focus::Details] {
                if !graph_visible && focus == Focus::Graph {
                    continue;
                }
                let mut app = shortcut_test_app();
                app.focus = focus;
                app.graph_visible = graph_visible;
                app.maximized = maximized;
                if focus == Focus::Details {
                    app.historical_commit = Some("m".into());
                }
                let shown = render_full_app(&mut app, width, height);
                let areas = (
                    app.graph_area,
                    app.staging_area,
                    app.diff_area,
                    app.details_area,
                );
                let focused_area = match focus {
                    Focus::Graph => app.graph_area,
                    Focus::Status => app.staging_panes(app.staging_area)[0],
                    Focus::Diff => app.diff_area,
                    Focus::Details => app.details_area,
                    _ => unreachable!(),
                };
                app.handle_key(KeyEvent::from(KeyCode::Char('H')));
                let hidden = render_full_app(&mut app, width, height);
                assert_eq!(
                    areas,
                    (
                        app.graph_area,
                        app.staging_area,
                        app.diff_area,
                        app.details_area
                    )
                );
                for (y, (shown, hidden)) in shown.lines().zip(hidden.lines()).enumerate() {
                    if focused_area.is_empty() || y != focused_area.bottom() as usize - 1 {
                        assert_eq!(shown, hidden, "only the focused bottom border may change");
                    }
                }
                assert_eq!(
                    (app.diff_scroll, app.diff_scroll_x, app.selected_status),
                    (0, 0, 0)
                );
            }
        }
    }
}

#[test]
fn panel_hints_fit_whole_items_beside_diff_metadata() {
    let mut app = shortcut_test_app();
    app.focus = Focus::Diff;
    app.maximized = true;
    for width in 5..130 {
        let screen = render_full_app(&mut app, width, 12);
        let footer = screen
            .lines()
            .nth(app.diff_area.bottom() as usize - 1)
            .unwrap();
        if width >= 22 {
            assert!(footer.contains("unstaged · unified"), "{width}: {footer}");
        }
        if footer.contains("Space") {
            assert!(footer.contains("Space stage file"), "{width}: {footer}");
        }
        if footer.contains("[/]") {
            assert!(footer.contains("[/] hunk"), "{width}: {footer}");
        }
        if footer.contains("h hun") {
            assert!(footer.contains("h hunk"), "{width}: {footer}");
        }
    }
    app.panel_hints_visible = false;
    let screen = render_full_app(&mut app, 100, 12);
    assert!(screen.contains("unstaged · unified"));
    assert!(!screen.contains("Space stage file"));
}

#[test]
fn panel_hints_keys_remain_distinct_across_terminal_themes() {
    for (background, no_color) in [
        (Color::Rgb(30, 30, 46), false),
        (Color::Rgb(255, 255, 255), false),
        (Color::Reset, true),
    ] {
        let mut app = shortcut_test_app();
        app.bg = Some(background);
        app.no_color = no_color;
        let mut terminal = Terminal::new(TestBackend::new(120, 40)).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let area = app.staging_panes(app.staging_area)[0];
        let buffer = terminal.backend().buffer();
        let y = area.bottom() - 1;
        let key = &buffer[(area.x + 2, y)];
        let description = &buffer[(area.x + 8, y)];
        assert_eq!(key.symbol(), "S");
        assert!(key.modifier.contains(Modifier::BOLD));
        assert!(!description.modifier.contains(Modifier::BOLD));
        if no_color {
            assert_eq!(key.fg, Color::Reset);
            assert_eq!(description.fg, Color::Reset);
        } else {
            assert_ne!(key.fg, description.fg);
        }

        app.focus = Focus::Diff;
        app.maximized = true;
        for (hunk_mode, line_mode, active) in [
            (false, false, "file"),
            (true, false, "hunk"),
            (false, true, "line"),
        ] {
            app.hunk_mode = hunk_mode;
            app.line_mode = line_mode;
            terminal.draw(|frame| app.draw(frame)).unwrap();
            let buffer = terminal.backend().buffer();
            let y = app.diff_area.bottom() - 1;
            let footer = (0..buffer.area.width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>();
            for label in ["file", "hunk", "line"] {
                let offset = footer.find(label).expect("all mode hints should fit");
                let x = footer[..offset].chars().count() as u16;
                let cell = &buffer[(x, y)];
                assert_eq!(cell.modifier.contains(Modifier::BOLD), label == active);
                if !no_color {
                    let active_x = footer[..footer.find(active).unwrap()].chars().count() as u16;
                    assert_eq!(cell.fg == buffer[(active_x, y)].fg, label == active);
                }
            }
        }
    }
}

fn open_filtered_commands(app: &mut App, query: &str) {
    render_full_app(app, 120, 40);
    app.handle_key(KeyEvent::from(KeyCode::Char(':')));
    assert!(
        app.command_picker.is_some(),
        "picker should open: {:?}",
        app.action_error
    );
    for character in query.chars() {
        app.handle_key(KeyEvent::from(KeyCode::Char(character)));
    }
}

#[test]
fn command_picker_is_scoped_to_the_panel_and_selection() {
    use CommandId::*;
    let mut app = shortcut_test_app();
    let ids = |app: &App| {
        app.panel_commands()
            .into_iter()
            .map(|command| command.id)
            .collect::<Vec<_>>()
    };
    assert!(ids(&app).contains(&ApplySelection));
    assert!(ids(&app).contains(&Discard));
    assert!(!ids(&app).contains(&Fetch));
    assert!(!ids(&app).contains(&Graph(GraphAction::CherryPick)));
    app.status_section = StatusSection::Staged;
    app.ensure_status_selection();
    assert!(!ids(&app).contains(&Discard));
    assert!(ids(&app).contains(&Commit));
    app.hunk_mode = true;
    let entries = app.panel_commands();
    assert_eq!(
        entries.iter().find(|entry| entry.id == Fixup).unwrap().key,
        ""
    );
    app.hunk_mode = false;
    app.focus = Focus::Diff;
    assert!(!ids(&app).contains(&Commit));
    assert!(!ids(&app).contains(&Stash));
    app.diff_path = Some("index.txt".into());
    app.set_diff_lines(parse_diff("@@ -1 +1 @@\n-old\n+new\n"));
    assert!(ids(&app).contains(&HunkMode));
    assert!(ids(&app).contains(&DiffMode));
    app.historical_commit = Some("m".into());
    assert!(!ids(&app).contains(&ApplySelection));
    assert!(!ids(&app).contains(&Discard));
    assert!(!ids(&app).contains(&Commit));
    assert!(ids(&app).contains(&PreviousHunk));
    app.focus = Focus::Status;
    assert_eq!(ids(&app), vec![Maximize]);
    app.focus = Focus::Details;
    assert_eq!(ids(&app), vec![Maximize]);
    app.focus = Focus::Graph;
    app.selected_graph = 1;
    assert!(ids(&app).contains(&Fetch));
    assert!(ids(&app).contains(&Graph(GraphAction::Pull)));
    assert!(!ids(&app).contains(&Graph(GraphAction::CherryPick)));
    app.selected_graph = 2;
    assert!(!ids(&app).contains(&Graph(GraphAction::Pull)));
    assert!(ids(&app).contains(&Graph(GraphAction::CherryPick)));
    app.remote_operation = Some(RemoteOperation::Fetch("origin".into()));
    assert!(ids(&app).is_empty());
}

#[test]
fn command_picker_is_modal_and_printable_keys_edit_the_query() {
    let mut app = shortcut_test_app();
    app.panel_hints_visible = false;
    open_filtered_commands(&mut app, "");
    assert!(app.status_line().to_string().contains("↑/↓ select"));
    let initial_focus = app.focus;
    let selection = app.selected_status;
    let count = app.command_picker.as_ref().unwrap().commands.len();
    app.handle_key(KeyEvent::from(KeyCode::Up));
    assert_eq!(app.command_picker.as_ref().unwrap().selected, count - 1);
    app.handle_key(KeyEvent::from(KeyCode::Down));
    assert_eq!(app.command_picker.as_ref().unwrap().selected, 0);
    for character in "qHj/k:".chars() {
        app.handle_key(KeyEvent::from(KeyCode::Char(character)));
    }
    assert_eq!(app.command_picker.as_ref().unwrap().query, "qHj/k:");
    app.handle_key(KeyEvent::from(KeyCode::Enter));
    assert!(
        app.command_picker.is_some(),
        "Enter with no matches must not run anything"
    );
    assert!(render_full_app(&mut app, 120, 40).contains("No matching commands"));
    app.handle_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
    assert!(app.command_picker.as_ref().unwrap().query.is_empty());
    assert!(!app.panel_hints_visible);
    app.handle_event(Event::Mouse(event::MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: app.graph_area.x + 2,
        row: app.graph_area.y + 1,
        modifiers: KeyModifiers::NONE,
    }));
    app.handle_key(KeyEvent::from(KeyCode::Esc));
    assert!(app.command_picker.is_none());
    assert_eq!((app.focus, app.selected_status), (initial_focus, selection));
    app.commit_dialog.set_open(true);
    app.commit_field = CommitField::Title;
    app.handle_key(KeyEvent::from(KeyCode::Char(':')));
    assert!(app.command_picker.is_none());
    assert_eq!(app.commit_dialog.title, ":");
}

#[test]
fn command_picker_uses_existing_staging_and_confirmation_workflows() {
    let (directory, mut app) = review_app("content");
    let (_other_directory, mut shortcut_app) = review_app("content");
    open_filtered_commands(&mut app, "stgsel");
    let picker = app.command_picker.as_ref().unwrap();
    let indices = commands::filtered_commands(&picker.commands, &picker.query);
    assert_eq!(picker.commands[indices[0]].id, CommandId::ApplySelection);
    app.handle_key(KeyEvent::from(KeyCode::Enter));
    shortcut_app.handle_key(KeyEvent::from(KeyCode::Char(' ')));
    assert_eq!(app.local_status, shortcut_app.local_status);
    assert_eq!(app.status_section, shortcut_app.status_section);
    assert_eq!(app.focus, shortcut_app.focus);
    assert!(app.command_picker.is_none());
    assert!(!review_git(directory.path(), &["diff", "--cached"]).is_empty());

    // A destructive command opens its existing confirmation; Enter in the
    // picker itself never confirms a reset or changes the commit history.
    let head = review_git(directory.path(), &["rev-parse", "HEAD"]);
    app.focus = Focus::Graph;
    app.selected_graph = 1;
    open_filtered_commands(&mut app, "reset");
    app.handle_key(KeyEvent::from(KeyCode::Enter));
    assert_eq!(app.graph_action, Some(GraphAction::Reset));
    assert_eq!(review_git(directory.path(), &["rev-parse", "HEAD"]), head);
}

#[test]
fn command_picker_rejects_stale_targets_and_defers_background_refreshes() {
    let mut app = shortcut_test_app();
    open_filtered_commands(&mut app, "stage");
    app.selected_status = 1;
    app.handle_key(KeyEvent::from(KeyCode::Enter));
    assert!(app.command_picker.is_none());
    assert!(app
        .action_error
        .as_deref()
        .unwrap()
        .contains("Selection changed"));

    app = shortcut_test_app();
    app.focus = Focus::Graph;
    app.selected_graph = 1;
    open_filtered_commands(&mut app, "reset");
    app.graph.head_name = Some("different-branch".into());
    app.handle_key(KeyEvent::from(KeyCode::Enter));
    assert!(app.command_picker.is_none());
    assert!(app.graph_action.is_none());
    assert!(app
        .action_error
        .as_deref()
        .unwrap()
        .contains("Selection changed"));

    let (_directory, mut app) = review_app("content");
    open_filtered_commands(&mut app, "");
    app.refresh.deadline = Some(Instant::now());
    app.poll_repository_refresh();
    assert!(!app.refresh.in_progress);
    assert!(app.refresh.deadline.is_some());
    app.handle_key(KeyEvent::from(KeyCode::Esc));
    app.poll_repository_refresh();
    assert!(app.refresh.in_progress);
}

#[test]
fn command_picker_conflict_actions_keep_preview_and_confirmation_separate() {
    let (directory, mut app) = review_app("modify-delete");
    let original = std::fs::read(directory.path().join("file.txt")).unwrap();
    let ids = app
        .panel_commands()
        .iter()
        .map(|command| command.id)
        .collect::<Vec<_>>();
    assert!(ids.contains(&CommandId::Conflict(ConflictSide::Theirs)));
    assert!(!ids.contains(&CommandId::ApplySelection));
    assert!(!ids.contains(&CommandId::PreviousHunk));
    open_filtered_commands(&mut app, "previewtheirs");
    app.handle_key(KeyEvent::from(KeyCode::Enter));
    assert!(app.three_way_view.as_ref().unwrap().result_preview);
    assert_eq!(
        std::fs::read(directory.path().join("file.txt")).unwrap(),
        original
    );
    open_filtered_commands(&mut app, "confirmconflict");
    app.handle_key(KeyEvent::from(KeyCode::Enter));
    assert!(!directory.path().join("file.txt").exists());
    assert!(review_git(directory.path(), &["ls-files", "-u"]).is_empty());
}

#[test]
fn command_picker_tracks_panel_edges_and_handles_small_terminals() {
    for focus in [Focus::Graph, Focus::Status, Focus::Diff, Focus::Details] {
        for (width, height) in [(120, 40), (60, 18), (24, 8)] {
            let mut app = shortcut_test_app();
            app.focus = focus;
            app.graph_visible = focus == Focus::Graph;
            if focus == Focus::Details {
                app.historical_commit = Some("m".into());
            }
            render_full_app(&mut app, width, height);
            let source = match focus {
                Focus::Graph => app.graph_area,
                Focus::Status => app.staging_panes(app.staging_area)[0],
                Focus::Details => app.details_area,
                _ => app.diff_area,
            };
            if let Some(area) = app.command_picker_area(app.panel_commands().len()) {
                assert_eq!(area.bottom(), source.bottom() - 1);
                assert_eq!(area.x, source.x + 1);
                assert_eq!(area.width, source.width - 2);
                assert!(area.y >= 1);
                app.handle_key(KeyEvent::from(KeyCode::Char(':')));
                assert!(app.command_picker.is_some());
                render_full_app(&mut app, width, height);
                app.handle_key(KeyEvent::from(KeyCode::Esc));
            }
        }
    }
    let mut app = shortcut_test_app();
    render_full_app(&mut app, 8, 4);
    app.handle_key(KeyEvent::from(KeyCode::Char(':')));
    assert!(app.command_picker.is_none());
    assert!(app.action_error.as_deref().unwrap().contains("too small"));
}

#[test]
fn command_picker_scrolls_and_remains_readable_across_terminal_themes() {
    for (background, no_color) in [
        (Color::Rgb(30, 30, 46), false),
        (Color::Rgb(255, 255, 255), false),
        (Color::Reset, true),
    ] {
        let mut app = shortcut_test_app();
        app.focus = Focus::Graph;
        app.selected_graph = 1;
        app.bg = Some(background);
        app.no_color = no_color;
        open_filtered_commands(&mut app, "");
        app.handle_key(KeyEvent::from(KeyCode::Up));
        let screen = render_full_app(&mut app, 120, 40);
        assert!(
            screen.contains("Maximize panel"),
            "last command should scroll into view"
        );
        let count = app.command_picker.as_ref().unwrap().commands.len();
        assert!(screen.contains(&format!("{count}/{count}")));
        let mut terminal = Terminal::new(TestBackend::new(120, 40)).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let area = app.command_picker_area(count).unwrap();
        let selected = &terminal.backend().buffer()[(area.x + 1, area.bottom() - 3)];
        assert_eq!(selected.symbol(), "M");
        assert!(selected.modifier.contains(Modifier::BOLD));
        if no_color {
            assert_eq!(selected.fg, Color::Reset);
            assert!(selected.modifier.contains(Modifier::UNDERLINED));
        }
        // Resizing cannot strand a hidden modal with no way to identify it.
        render_full_app(&mut app, 8, 4);
        assert!(app.status_line().to_string().contains("Esc close"));
        app.handle_key(KeyEvent::from(KeyCode::Esc));
        assert!(app.command_picker.is_none());
    }
}

#[test]
fn command_picker_filtering_is_fuzzy_case_insensitive_and_stable() {
    let mut app = shortcut_test_app();
    app.focus = Focus::Graph;
    app.selected_graph = 1;
    let entries = app.panel_commands();
    let labels = |query: &str| {
        commands::filtered_commands(&entries, query)
            .into_iter()
            .map(|i| entries[i].label)
            .collect::<Vec<_>>()
    };
    assert_eq!(labels("")[0], "Fetch");
    assert_eq!(labels("FeTcH")[0], "Fetch");
    assert_eq!(labels("chktbr")[0], "Checkout branch");
    assert_eq!(labels("download")[0], "Fetch");
    assert!(labels("no-such-command").is_empty());
    let first = labels("co");
    assert_eq!(first, labels("co"));
    assert!(first.iter().any(|label| label.contains("Checkout")));
}

#[test]
fn remote_operation_shows_progress_and_keeps_graph_navigation_available() {
    let mut app = App::new(synthetic_graph(), Vec::new(), None);
    app.remote_operation = Some(RemoteOperation::Fetch("origin".into()));
    app.remote_started = Some(Instant::now());
    app.focus = Focus::Graph;

    assert!(app.status_line().to_string().contains("Fetch in progress"));
    assert!(!app.handle_key(KeyEvent::from(KeyCode::Down)));
    assert_eq!(app.selected_graph, 1);
    assert!(!app.handle_key(KeyEvent::from(KeyCode::Char('x'))));
    assert!(
        app.graph_action.is_none(),
        "mutating graph actions are ignored during remote work"
    );
}

#[test]
fn status_rows_keep_line_totals_visible_in_narrow_columns() {
    let paths = ["a.rs", "a-much-longer-file-name.rs"];
    let status = paths
        .iter()
        .map(|path| StatusEntry {
            original_path: None,
            path: (*path).to_string().into(),
            index: ' ',
            worktree: 'M',
        })
        .collect();
    let mut app = App::new(GraphModel::default(), status, None);
    app.diff_stats
        .insert((paths[0].to_string().into(), false), (2, 1));
    app.diff_stats
        .insert((paths[1].to_string().into(), false), (1, 1));
    app.diff_hunk_counts
        .insert(paths[0].to_string().into(), (1, 2));
    app.diff_hunk_counts
        .insert(paths[1].to_string().into(), (10, 12));

    for width in 7..=48 {
        let lines = paths
            .iter()
            .enumerate()
            .map(|(index, _)| app.file_status_line(index, false, width))
            .collect::<Vec<_>>();
        for line in &lines {
            assert!(line.width() <= width, "row exceeds width {width}: {line:?}");
            assert!(
                line.to_string().contains("-1"),
                "removal count clipped at width {width}: {line:?}"
            );
            assert_eq!(
                line.spans
                    .iter()
                    .find(|span| span.content.contains("-1"))
                    .unwrap()
                    .style
                    .fg,
                Some(Color::Red)
            );
            assert_eq!(
                line.spans
                    .iter()
                    .find(|span| span.content.contains('+'))
                    .unwrap()
                    .style
                    .fg,
                Some(Color::Green)
            );
            assert!(!line.style.add_modifier.contains(Modifier::REVERSED));
        }
        let removal_column = |line: &Line<'static>| {
            let text = line.to_string();
            text[..text.rfind("-1").unwrap()].chars().count()
        };
        assert_eq!(
            removal_column(&lines[0]),
            removal_column(&lines[1]),
            "removal stats drift at width {width}"
        );
    }
}

#[test]
fn devicon_colors_parse_hex() {
    assert_eq!(
        super::presentation::devicon_color("#89e051"),
        Color::Rgb(0x89, 0xe0, 0x51)
    );
    assert_eq!(
        super::presentation::devicon_color("89e051"),
        Color::Rgb(0x89, 0xe0, 0x51)
    );
    assert_eq!(super::presentation::devicon_color("bogus"), Color::Gray);
}

#[test]
fn status_rows_show_file_type_icons() {
    let status = vec![StatusEntry {
        original_path: None,
        path: "src/main.rs".to_string().into(),
        index: ' ',
        worktree: 'M',
    }];
    let app = App::new(GraphModel::default(), status, None);
    let line = app.file_status_line(0, false, 80).to_string();
    let rust = devicons::icon_for_file("src/main.rs", &Some(devicons::Theme::Dark));
    assert!(
        line.contains(rust.icon),
        "expected the rust icon in {line:?}"
    );

    let status = vec![StatusEntry {
        original_path: None,
        path: "NOTES".to_string().into(),
        index: ' ',
        worktree: 'M',
    }];
    let app = App::new(GraphModel::default(), status, None);
    let line = app.file_status_line(0, false, 80).to_string();
    let unknown = devicons::icon_for_file("NOTES", &Some(devicons::Theme::Dark));
    assert!(
        line.contains(unknown.icon),
        "expected the default file icon in {line:?}"
    );
}

#[test]
fn dimmed_graph_keeps_lane_color_and_darkens_it_instead_of_graying_it() {
    let mut line = Line::from(vec![
        Span::styled("●", Style::default().fg(Color::LightCyan)),
        Span::raw(" "),
        Span::styled(
            "commit summary",
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            " branch ",
            Style::default().fg(Color::Black).bg(Color::LightGreen),
        ),
        Span::styled(
            " inactive pill ",
            Style::default()
                .fg(Color::Rgb(80, 80, 80))
                .bg(Color::LightBlue),
        ),
        Span::styled(
            "cap",
            Style::default()
                .fg(Color::LightBlue)
                .bg(Color::Rgb(80, 80, 80)),
        ),
    ]);

    dim_graph_line(&mut line, 0, 1, Some(Color::Rgb(80, 80, 80)), &[None; 16]);

    assert_eq!(line.spans[0].style.fg, Some(Color::Cyan));
    assert_eq!(line.spans[2].style.fg, Some(Color::DarkGray));
    assert_eq!(line.spans[3].style.bg, Some(Color::Rgb(0, 205, 0)));
    assert_eq!(line.spans[4].style.fg, Some(Color::Rgb(235, 239, 247)));
    assert_eq!(line.spans[4].style.bg, Some(Color::Rgb(0, 0, 238)));
    assert_eq!(line.spans[5].style.fg, line.spans[4].style.bg);
    assert!(!line.spans[4].style.add_modifier.contains(Modifier::DIM));
    assert!(!line.spans[5].style.add_modifier.contains(Modifier::DIM));
}

#[test]
fn dim_palette_uses_terminal_theme_colors() {
    let expected = [
        Color::Blue,
        Color::Green,
        Color::Yellow,
        Color::Magenta,
        Color::Cyan,
        Color::Red,
        Color::Gray,
    ];
    let mut theme: TerminalAnsiPalette = [None; 16];
    theme[12] = Some(Color::Rgb(140, 90, 220));
    for (active, dimmed) in PALETTE.into_iter().zip(expected) {
        assert_eq!(darker_color(active, &[None; 16]), dimmed);
    }
    assert_eq!(
        darker_color(Color::LightBlue, &theme),
        Color::Rgb(70, 45, 110)
    );
}

#[test]
fn conflict_side_border_dims_only_the_non_selected_commit_color() {
    let mut theme: TerminalAnsiPalette = [None; 16];
    theme[12] = Some(Color::Rgb(140, 90, 220));

    let selected = conflict_side_border_style(Color::LightBlue, true, &theme);
    let unselected = conflict_side_border_style(Color::LightBlue, false, &theme);

    assert_eq!(selected.fg, Some(Color::LightBlue));
    assert!(selected.add_modifier.contains(Modifier::BOLD));
    assert_eq!(unselected.fg, Some(Color::Rgb(70, 45, 110)));
    assert!(!unselected.add_modifier.contains(Modifier::BOLD));
}

#[test]
fn current_branch_includes_commits_reachable_through_merge_parents() {
    let mut graph = synthetic_graph();
    graph.commits.push(c("unmerged", &[], "unmerged", 0));

    let current = current_branch_ids(&graph);

    assert!(current.contains("m"));
    assert!(current.contains("l"));
    assert!(current.contains("r"));
    assert!(current.contains("b"));
    assert!(!current.contains("unmerged"));
}

#[test]
fn horizontal_graph_scroll_keeps_selected_commit_node_visible() {
    let mut app = App::new(synthetic_graph(), Vec::new(), None);
    let (row_index, node_col) = app
        .rows
        .iter()
        .enumerate()
        .find_map(|(index, row)| row.node_col.filter(|&col| col > 0).map(|col| (index, col)))
        .expect("fixture has a commit on a non-first lane");

    app.select_graph_index(row_index);
    for _ in 0..node_col + 2 {
        app.handle_key(KeyEvent::from(KeyCode::Right));
    }
    assert_eq!(app.scroll_x, node_col);

    app.select_graph_index(0);
    assert!(app.scroll_x <= app.selected_graph_node_col().unwrap_or(0));
}

#[test]
fn graph_action_popup_is_modal_to_global_shortcuts() {
    let mut app = App::new(synthetic_graph(), Vec::new(), None);
    app.graph_action = Some(GraphAction::Branch);
    app.focus = Focus::Commit;

    assert!(!app.handle_key(KeyEvent::from(KeyCode::Char('q'))));
    assert_eq!(app.graph_action_input, "q");
    let selected = app.selected_graph;
    assert!(!app.handle_key(KeyEvent::from(KeyCode::Down)));
    assert_eq!(app.selected_graph, selected);
    assert!(app.graph_action.is_some());
}

#[test]
fn popup_options_use_arrows_while_name_fields_accept_hjkl() {
    let mut app = App::new(synthetic_graph(), Vec::new(), None);
    app.graph_action = Some(GraphAction::Reset);
    app.focus = Focus::Commit;
    app.reset_focus = 1;
    app.handle_key(KeyEvent::from(KeyCode::Char('j')));
    assert_eq!(app.reset_focus, 1);
    app.handle_key(KeyEvent::from(KeyCode::Down));
    assert_eq!(app.reset_focus, 2);

    app.graph_action = Some(GraphAction::Branch);
    app.graph_action_input.clear();
    app.commit_field = CommitField::Title;
    app.handle_key(KeyEvent::from(KeyCode::Char('j')));
    assert_eq!(app.graph_action_input, "j");
}

#[test]
fn text_fields_move_the_insertion_cursor_with_arrows() {
    let mut app = App::new(synthetic_graph(), Vec::new(), None);
    app.graph_action = Some(GraphAction::Branch);
    app.focus = Focus::Commit;
    app.graph_action_input = "branch".into();
    app.graph_action_cursor = 6;

    app.handle_key(KeyEvent::from(KeyCode::Left));
    app.handle_key(KeyEvent::from(KeyCode::Char('X')));
    assert_eq!(app.graph_action_input, "brancXh");
    app.handle_key(KeyEvent::from(KeyCode::Backspace));
    assert_eq!(app.graph_action_input, "branch");

    app.graph_action = None;
    app.commit_dialog.set_open(true);
    app.commit_field = CommitField::Title;
    app.commit_dialog.title = "abcd".into();
    app.commit_dialog.title_cursor = 2;
    app.handle_key(KeyEvent::from(KeyCode::Right));
    app.handle_key(KeyEvent::from(KeyCode::Char('X')));
    assert_eq!(app.commit_dialog.title, "abcXd");

    app.commit_field = CommitField::Description;
    app.commit_dialog.description = "one\ntwo".into();
    app.commit_dialog.description_cursor = app.commit_dialog.description.chars().count();
    app.handle_key(KeyEvent::from(KeyCode::Up));
    app.handle_key(KeyEvent::from(KeyCode::Char('X')));
    assert_eq!(app.commit_dialog.description, "oneX\ntwo");
}

#[test]
fn reword_and_all_name_popups_edit_at_the_arrow_cursor() {
    let mut app = App::new(synthetic_graph(), Vec::new(), None);
    app.handle_key(KeyEvent::from(KeyCode::Char('w')));
    assert!(matches!(app.commit_dialog.mode, CommitMode::Reword(_)));
    app.commit_dialog.title = "message".into();
    app.commit_dialog.title_cursor = 3;
    app.handle_key(KeyEvent::from(KeyCode::Left));
    app.handle_key(KeyEvent::from(KeyCode::Char('X')));
    assert_eq!(app.commit_dialog.title, "meXssage");
    assert_eq!(app.commit_dialog.title_cursor, 3);

    app.commit_field = CommitField::Description;
    app.commit_dialog.description = "body".into();
    app.commit_dialog.description_cursor = 2;
    app.handle_key(KeyEvent::from(KeyCode::Right));
    app.handle_key(KeyEvent::from(KeyCode::Char('X')));
    assert_eq!(app.commit_dialog.description, "bodXy");

    app.commit_dialog.set_open(false);
    app.graph_action = Some(GraphAction::Branch);
    app.commit_field = CommitField::Title;
    for action in [GraphAction::Branch, GraphAction::Tag, GraphAction::Rename] {
        app.graph_action = Some(action);
        app.graph_action_input = "branch".into();
        app.graph_action_cursor = 3;
        app.handle_key(KeyEvent::from(KeyCode::Left));
        app.handle_key(KeyEvent::from(KeyCode::Char('X')));
        assert_eq!(app.graph_action_input, "brXanch", "for {action:?}");
        assert_eq!(app.graph_action_cursor, 3, "for {action:?}");
    }
}

#[test]
fn graph_action_popups_ignore_commit_editor_keys() {
    let mut app = App::new(synthetic_graph(), Vec::new(), None);
    app.graph_action = Some(GraphAction::Fetch);
    app.focus = Focus::Commit;
    app.commit_dialog.title = "keep".into();
    app.commit_dialog.description = "body".into();
    app.commit_field = CommitField::Title;

    app.handle_key(KeyEvent::from(KeyCode::Char('z')));
    app.handle_key(KeyEvent::from(KeyCode::Backspace));
    app.handle_key(KeyEvent::from(KeyCode::F(2)));
    assert_eq!(app.commit_dialog.title, "keep");
    assert_eq!(app.commit_dialog.description, "body");
}

#[test]
fn page_down_moves_the_focused_selection() {
    let mut app = App::new(synthetic_graph(), Vec::new(), None);
    app.focus = Focus::Graph;
    let before = app.selected_graph;
    app.handle_key(KeyEvent::from(KeyCode::PageDown));
    assert!(
        app.selected_graph > before,
        "PageDown should page the graph selection"
    );
    app.handle_key(KeyEvent::from(KeyCode::PageUp));
    assert_eq!(app.selected_graph, before);
}

#[test]
fn rebase_plan_actions_and_reordering_are_keyboard_editable() {
    let entry = |id: &str, action| RebasePlanEntry {
        id: id.into(),
        subject: format!("{id} subject"),
        tail: format!("{id} subject"),
        action,
        title: format!("{id} subject"),
        description: String::new(),
    };
    let mut app = App::new(synthetic_graph(), Vec::new(), None);
    app.rebase_plan = Some(RebasePlanState {
        plan: RebasePlan {
            target: "a".into(),
            upstream: Some("parent".into()),
            blocks: vec![
                RebasePlanBlock::Control("label onto".into()),
                RebasePlanBlock::Commits(vec![
                    entry("first", RebaseTodoAction::Pick),
                    entry("second", RebaseTodoAction::Pick),
                ]),
                RebasePlanBlock::Merge(entry("merge", RebaseTodoAction::Merge)),
            ],
        },
        selected: 0,
    });

    app.handle_rebase_plan_key(KeyEvent::from(KeyCode::Char('e')));
    assert_eq!(
        plan_entry_at(&app.rebase_plan.as_ref().unwrap().plan, 0)
            .unwrap()
            .action,
        RebaseTodoAction::Edit
    );
    app.handle_rebase_plan_key(KeyEvent::from(KeyCode::Down));
    app.handle_rebase_plan_key(KeyEvent::from(KeyCode::Char('s')));
    assert_eq!(
        plan_entry_at(&app.rebase_plan.as_ref().unwrap().plan, 1)
            .unwrap()
            .action,
        RebaseTodoAction::Squash
    );
    app.handle_rebase_plan_key(KeyEvent::new(KeyCode::Up, KeyModifiers::ALT));
    let plan = &app.rebase_plan.as_ref().unwrap().plan;
    let RebasePlanBlock::Commits(entries) = &plan.blocks[1] else {
        panic!("commit block")
    };
    assert_eq!(entries[0].id, "second");
    assert_eq!(entries[1].id, "first");

    app.handle_rebase_plan_key(KeyEvent::from(KeyCode::Down));
    app.handle_rebase_plan_key(KeyEvent::from(KeyCode::Down));
    app.handle_rebase_plan_key(KeyEvent::from(KeyCode::Char('e')));
    assert!(app
        .action_error
        .as_deref()
        .unwrap()
        .contains("Merge commits are fixed"));
}

#[test]
fn reword_opens_editor_for_selected_merge_commit() {
    let mut graph = synthetic_graph();
    graph.commits[0].message = "Original body\n".into();
    let mut app = App::new(graph, Vec::new(), None);

    app.handle_key(KeyEvent::from(KeyCode::Char('w')));

    assert!(app.commit_dialog.visible());
    assert_eq!(app.commit_dialog.title, "merge");
    assert_eq!(app.commit_dialog.description, "Original body");
    assert_eq!(app.commit_dialog.mode, CommitMode::Reword("m".into()));
}

#[test]
fn edit_shortcut_opens_confirmation_for_selected_merge_commit() {
    let mut app = App::new(synthetic_graph(), Vec::new(), None);

    app.handle_key(KeyEvent::from(KeyCode::Char('e')));
    assert!(app.commit_dialog.visible());
    assert!(app.commit_dialog.confirming());
    assert_eq!(app.commit_dialog.mode, CommitMode::Edit("m".into()));

    app.handle_key(KeyEvent::from(KeyCode::Esc));
    assert!(!app.commit_dialog.visible());
    assert_eq!(app.focus, Focus::Graph);
}

#[test]
fn reword_and_edit_explain_when_graph_is_not_focused() {
    let mut app = App::new(
        synthetic_graph(),
        vec![StatusEntry {
            original_path: None,
            path: "file".into(),
            index: ' ',
            worktree: 'M',
        }],
        None,
    );

    app.handle_key(KeyEvent::from(KeyCode::Char('w')));
    assert!(app
        .action_error
        .as_deref()
        .unwrap()
        .contains("Focus the Graph"));
    app.handle_key(KeyEvent::from(KeyCode::Tab));
    app.handle_key(KeyEvent::from(KeyCode::Char('e')));
    assert!(app
        .action_error
        .as_deref()
        .unwrap()
        .contains("Select a commit row"));
}

fn c(id: &str, parents: &[&str], summary: &str, ts: i64) -> Commit {
    Commit {
        id: id.to_string(),
        parents: parents.iter().map(|p| p.to_string()).collect(),
        summary: summary.to_string(),
        message: summary.to_string(),
        author_name: "T".into(),
        author_email: "t@e".into(),
        timestamp: ts,
        committer_timestamp: ts,
        timezone_offset: 0,
        committer_timezone_offset: 0,
    }
}

fn synthetic_graph() -> GraphModel {
    GraphModel {
        commits: vec![
            c("m", &["l", "r"], "merge", 4),
            c("l", &["b"], "left", 3),
            c("r", &["b"], "right", 2),
            c("b", &[], "base", 1),
        ],
        refs: vec![
            RefLabel {
                kind: RefKind::LocalBranch,
                name: "main".into(),
                id: "m".into(),
            },
            RefLabel {
                kind: RefKind::Tag,
                name: "v1".into(),
                id: "b".into(),
            },
        ],
        branch_tracking: Vec::new(),
        head_id: Some("m".into()),
        head_name: Some("main".into()),
    }
}

fn render(app: &mut App, w: u16, h: u16) -> Vec<String> {
    let backend = TestBackend::new(w, h);
    let mut terminal = Terminal::new(backend).unwrap();
    let lines: Vec<Line> = app
        .rows
        .iter()
        .skip(app.scroll_y)
        .take(h as usize)
        .map(|row| app.render_row(row, w as usize))
        .collect();
    terminal
        .draw(|f| f.render_widget(Paragraph::new(lines), f.area()))
        .unwrap();
    let buffer = terminal.backend().buffer().clone();
    let width = buffer.area.width as usize;
    buffer
        .content()
        .chunks(width)
        .map(|row| {
            row.iter()
                .map(|c| c.symbol())
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect()
}

/// The right-hand SHA/author/date columns as rendered by `render_row`.
fn column_tail(_app: &App, commit: &Commit) -> String {
    let sha: String = commit.id.chars().take(7).collect();
    format!("{sha:>7}")
}

#[test]
fn renders_graph_rows_with_lane_glyphs_and_labels() {
    let mut app = App::new(synthetic_graph(), vec![], None);
    app.bg = Some(Color::Rgb(0, 0, 0));
    let text = render(&mut app, 50, 8);
    let (m, l, r, b) = (
        &app.graph.commits[0],
        &app.graph.commits[1],
        &app.graph.commits[2],
        &app.graph.commits[3],
    );
    assert!(
        text[0].starts_with(&format!(
            "▲─╮ {PILL_LEFT} {HEAD_BRANCH_MARKER} main {PILL_RIGHT} merge"
        )),
        "{}",
        text[0]
    );
    assert!(text[0].ends_with(&column_tail(&app, m)), "{}", text[0]);
    assert!(text[1].starts_with("● │ left"));
    assert!(text[1].ends_with(&column_tail(&app, l)), "{}", text[1]);
    assert!(text[2].starts_with("│ ● right"));
    assert!(text[2].ends_with(&column_tail(&app, r)), "{}", text[2]);
    assert!(text[3].starts_with(&format!("●─╯ {PILL_LEFT} {TAG_GLYPH} v1 {PILL_RIGHT} base")));
    assert!(text[3].ends_with(&column_tail(&app, b)), "{}", text[3]);
}

#[test]
fn graph_ref_pills_wrap_and_keep_late_tags_visible() {
    let mut graph = synthetic_graph();
    for index in 0..5 {
        graph.refs.push(RefLabel {
            kind: RefKind::LocalBranch,
            name: format!("topic/branch-{index}"),
            id: "m".into(),
        });
    }
    graph.refs.push(RefLabel {
        kind: RefKind::Tag,
        name: "tag-release".into(),
        id: "m".into(),
    });
    let mut app = App::new(graph, Vec::new(), None);
    app.ensure_graph_visual_layout(34);

    assert!(app.graph_visual_line_total() > app.rows.len());
    assert_eq!(app.graph_visual_selection_at(1), Some(0));
    let row = &app.rows[0];
    let mut rendered = app.render_row(row, 34).to_string();
    for continuation in 0..app.graph_visual_offsets[1].saturating_sub(1) {
        rendered.push_str(
            &app.render_row_continuation(row, 0, 34, continuation)
                .to_string(),
        );
    }
    assert!(rendered.contains("tag-release"), "{rendered:?}");
    for index in 0..5 {
        assert!(rendered.contains(&format!("topic/branch-{index}")));
    }

    app.graph_area = Rect::new(0, 0, 36, 10);
    app.scroll_y = 1;
    app.handle_mouse(2, 1);
    assert_eq!(
        app.selected_graph, 0,
        "clicking a wrapped ref selects its commit"
    );
}

#[test]
fn full_file_context_maps_compact_hunks_to_display_changes() {
    let mut app = App::new(synthetic_graph(), Vec::new(), None);
    let compact = "@@ -1,2 +1,2 @@\n before\n-old one\n+new one\n@@ -20,2 +20,2 @@\n before\n-old two\n+new two\n";
    let full = "@@ -1,2 +1,2 @@\n before\n-old one\n+new one\n middle context\n@@ -20,2 +20,2 @@\n before\n-old two\n+new two\n";
    app.full_file_context = true;
    app.apply_diff_presentation(DiffPresentation {
        display: full.into(),
        patch: compact.into(),
    });

    assert_eq!(app.hunk_header_indices.len(), 2);
    assert_eq!(app.hunk_display_changes.len(), 2);
    assert!(app.hunk_display_changes[0]
        .iter()
        .any(|index| app.diff_lines[*index].text.contains("new one")));
    assert!(app.hunk_display_changes[1]
        .iter()
        .any(|index| app.diff_lines[*index].text.contains("new two")));
}

#[test]
fn compact_graph_keeps_one_row_per_commit() {
    let mut app = App::new(synthetic_graph(), vec![], None);
    let text = render(&mut app, 50, 4);
    assert_eq!(text.len(), 4);
    assert!(text[0].starts_with("▲─╮"));
    assert!(text[1].starts_with("● │"));
}

#[test]
fn branch_label_matches_lane_color() {
    let app = App::new(synthetic_graph(), vec![], None);
    assert_ne!(
        PALETTE[0],
        Color::LightCyan,
        "first branch should contrast with panel borders"
    );
    let backend = TestBackend::new(50, 8);
    let mut terminal = Terminal::new(backend).unwrap();
    let row = app.render_row(&app.rows[0], 50);
    let sha_color = row.spans.last().unwrap().style.fg;
    terminal
        .draw(|f| f.render_widget(Paragraph::new(vec![row]), f.area()))
        .unwrap();
    let buffer = terminal.backend().buffer().clone();

    // Row 0 is the merge commit, node on lane color 0.
    let nc = app.rows[0].node_col.unwrap();
    let expected = PALETTE[app.rows[0].colors[nc] % PALETTE.len()];
    assert_eq!(
        sha_color,
        Some(Color::DarkGray),
        "ordinary commit SHAs stay gray"
    );
    let main_column = (0..buffer.area.width)
        .find(|&column| buffer.cell((column, 0)).unwrap().symbol() == "m")
        .expect("main label cell");
    let cell = buffer.cell((main_column, 0)).expect("main label cell");
    // Reverse-video pill: fg carries the branch color and is swapped to bg.
    assert_eq!(
        cell.style().fg,
        Some(presentation::pill_fill_color(
            expected,
            &app.terminal_palette
        ))
    );
    assert!(
        cell.style().add_modifier.contains(Modifier::REVERSED),
        "label must be a negative (reversed) pill"
    );
}

#[test]
fn local_branch_label_shows_ahead_and_behind_counts() {
    let mut app = App::new(synthetic_graph(), vec![], None);
    app.bg = Some(Color::Rgb(0, 0, 0));
    app.graph.branch_tracking.push(BranchTracking {
        branch: "main".into(),
        upstream: "origin/main".into(),
        ahead: 3,
        behind: 2,
        gone: false,
    });
    app.rebuild_graph_indexes();
    let row = app.render_row(&app.rows[0], 100).to_string();
    assert!(
        row.contains(&format!("main {AHEAD_GLYPH}3 {BEHIND_GLYPH}2")),
        "tracking counts missing from branch label: {row}"
    );
}

#[test]
fn pill_indicators_use_nerd_glyphs_and_share_the_branch_foreground() {
    for background in [
        None,
        Some(Color::Rgb(0, 0, 0)),
        Some(Color::Rgb(250, 250, 250)),
        Some(Color::White),
    ] {
        for active in [false, true] {
            let mut graph = synthetic_graph();
            graph.refs.push(RefLabel {
                kind: RefKind::RemoteBranch,
                name: "origin/main".into(),
                id: "m".into(),
            });
            graph.branch_tracking.push(BranchTracking {
                branch: "main".into(),
                upstream: "origin/main".into(),
                ahead: 3,
                behind: 2,
                gone: false,
            });
            let mut app = App::new(graph, vec![], None);
            app.bg = background;
            let mut line = app.render_row(&app.rows[0], 100);
            app.style_graph_selection(&mut line, active);
            let mut terminal = Terminal::new(TestBackend::new(100, 1)).unwrap();
            terminal
                .draw(|frame| {
                    frame.render_widget(Paragraph::new(vec![line]), frame.area());
                    app.apply_terminal_theme(frame.buffer_mut());
                })
                .unwrap();
            let buffer = terminal.backend().buffer();
            let label = (0..100)
                .map(|column| buffer.cell((column, 0)).unwrap())
                .find(|cell| cell.symbol() == "m")
                .unwrap();
            for glyph in [REMOTE_GLYPH, AHEAD_GLYPH, BEHIND_GLYPH] {
                assert!(
                    glyph.chars().all(|ch| matches!(ch as u32, 0xe000..=0xf8ff)),
                    "indicators must use private-use glyphs rather than emoji-capable symbols"
                );
                let indicator = (0..100)
                    .map(|column| buffer.cell((column, 0)).unwrap())
                    .find(|cell| cell.symbol() == glyph)
                    .expect("Nerd Font indicator");
                assert_eq!(indicator.fg, label.fg);
                assert_eq!(indicator.bg, label.bg);
                assert_eq!(indicator.modifier, label.modifier);
                assert_eq!(Line::from(glyph).width(), 1);
            }
        }
    }
}

#[test]
fn dimmed_pill_text_and_indicators_have_readable_contrast() {
    let mut graph = synthetic_graph();
    graph.refs.push(RefLabel {
        kind: RefKind::RemoteBranch,
        name: "origin/main".into(),
        id: "m".into(),
    });
    graph.branch_tracking.push(BranchTracking {
        branch: "main".into(),
        upstream: "origin/main".into(),
        ahead: 3,
        behind: 4,
        gone: false,
    });
    let mut app = App::new(graph, vec![], None);
    app.bg = Some(Color::Rgb(30, 30, 46));
    app.terminal_palette[12] = Some(Color::Rgb(116, 168, 252));
    app.current_branch_ids.clear();
    app.focus = Focus::Graph;
    let mut terminal = Terminal::new(TestBackend::new(160, 30)).unwrap();
    terminal.draw(|frame| app.draw(frame)).unwrap();
    let buffer = terminal.backend().buffer();
    let y = app.graph_area.y + 1;
    let label = (app.graph_area.x + 1..app.graph_area.right() - 1)
        .map(|x| buffer.cell((x, y)).unwrap())
        .find(|cell| cell.symbol() == "m")
        .unwrap();
    assert_eq!(label.bg, Color::Rgb(58, 84, 126));
    assert!(
        matches!(label.fg, Color::Rgb(r, g, b) if r >= 200 && g >= 200 && b >= 200),
        "dark pill requires an explicitly light foreground: {:?}",
        label.fg
    );
    for glyph in [REMOTE_GLYPH, AHEAD_GLYPH, BEHIND_GLYPH] {
        let cell = (app.graph_area.x + 1..app.graph_area.right() - 1)
            .map(|x| buffer.cell((x, y)).unwrap())
            .find(|cell| cell.symbol() == glyph)
            .unwrap();
        assert_eq!((cell.fg, cell.bg), (label.fg, label.bg));
    }
    if let Ok(path) = std::env::var("FIGIT_PILL_PREVIEW") {
        let css = |color: Color, fallback: &str| match color {
            Color::Rgb(r, g, b) => format!("rgb({r},{g},{b})"),
            _ => fallback.to_owned(),
        };
        let mut html = String::from("<!doctype html><meta charset='utf-8'><style>body{background:#1e1e2e;color:#cdd6f4;padding:24px;font-family:monospace}pre{font:18px 'JetBrainsMonoNL Nerd Font Mono',monospace}h3{font:16px system-ui}</style><h3>Actual Figit render: explicitly contrasted pill text</h3><pre>");
        for x in app.graph_area.x + 1..app.graph_area.right() - 1 {
            let cell = buffer.cell((x, y)).unwrap();
            let text = cell
                .symbol()
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            html.push_str(&format!(
                "<span style='color:{};background:{}'>{text}</span>",
                css(cell.fg, "#cdd6f4"),
                css(cell.bg, "#1e1e2e")
            ));
        }
        html.push_str("</pre><p>Foreground: RGB(235,239,247) · Fill: RGB(58,84,126)</p>");
        std::fs::write(path, html).unwrap();
    }
}

#[test]
fn rendered_pills_keep_contrast_in_light_dark_and_dimmed_rows() {
    let luminance = |color: Color| {
        let Color::Rgb(r, g, b) = color else {
            panic!("expected resolved RGB, got {color:?}")
        };
        let channel = |value: u8| {
            let value = f64::from(value) / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b)
    };
    for light in [false, true] {
        for dimmed in [false, true] {
            for lane in 0..PALETTE.len() {
                let mut app = App::new(synthetic_graph(), vec![], None);
                app.bg = Some(if light {
                    Color::Rgb(250, 250, 250)
                } else {
                    Color::Rgb(30, 30, 46)
                });
                app.rows[0].colors.fill(lane);
                if dimmed {
                    app.current_branch_ids.clear();
                }
                let mut terminal = Terminal::new(TestBackend::new(160, 30)).unwrap();
                terminal.draw(|frame| app.draw(frame)).unwrap();
                let buffer = terminal.backend().buffer();
                let row = app.graph_area.y + 1;
                let label = (app.graph_area.x + 1..app.graph_area.right() - 1)
                    .map(|x| buffer.cell((x, row)).unwrap())
                    .find(|cell| cell.symbol() == "m")
                    .unwrap();
                let foreground = luminance(label.fg);
                let background = luminance(label.bg);
                let ratio =
                    (foreground.max(background) + 0.05) / (foreground.min(background) + 0.05);
                assert!(ratio >= 4.5, "light={light}, dimmed={dimmed}, lane={lane}, fg={:?}, bg={:?}, contrast={ratio}", label.fg, label.bg);
            }
        }
    }
}

#[test]
fn light_selection_surfaces_share_one_background() {
    let mut app = App::new(synthetic_graph(), vec![], None);
    app.bg = Some(Color::Rgb(246, 233, 221));
    let mut buffer = ratatui::buffer::Buffer::empty(Rect::new(0, 0, 4, 1));
    for (index, style) in [
        app.selection_style(true),
        app.selection_style(false),
        app.button_style(true),
        Style::default().bg(Color::Rgb(45, 50, 65)),
    ]
    .into_iter()
    .enumerate()
    {
        buffer.cell_mut((index as u16, 0)).unwrap().set_style(style);
    }
    app.apply_terminal_theme(&mut buffer);
    let expected = buffer.content[0].bg;
    assert!(buffer.content.iter().all(|cell| cell.bg == expected));
}

#[test]
fn light_diff_semantic_text_is_readable_on_normal_and_emphasized_bands() {
    let mut app = App::new(synthetic_graph(), vec![], None);
    app.bg = Some(Color::Rgb(246, 233, 221));
    let mut buffer = ratatui::buffer::Buffer::empty(Rect::new(0, 0, 4, 1));
    for (index, kind) in [DiffKind::Added, DiffKind::Removed].into_iter().enumerate() {
        for (emphasized, background) in [
            diff_background(kind),
            Some(if kind == DiffKind::Added {
                Color::Rgb(54, 91, 60)
            } else {
                Color::Rgb(107, 60, 66)
            }),
        ]
        .into_iter()
        .enumerate()
        {
            buffer
                .cell_mut((index as u16 * 2 + emphasized as u16, 0))
                .unwrap()
                .set_symbol("+")
                .set_fg(diff_color(kind))
                .set_bg(background.unwrap());
        }
    }
    app.apply_terminal_theme(&mut buffer);
    let luminance = |color: Color| {
        let Color::Rgb(r, g, b) = color else {
            panic!("expected RGB")
        };
        let linear = |value: u8| {
            let value = f64::from(value) / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
    };
    for cell in &buffer.content {
        let foreground = luminance(cell.fg);
        let background = luminance(cell.bg);
        let contrast = (foreground.max(background) + 0.05) / (foreground.min(background) + 0.05);
        assert!(contrast >= 4.5, "diff contrast {contrast}: {cell:?}");
    }
    assert_ne!(buffer.content[0].bg, buffer.content[1].bg);
    assert_ne!(buffer.content[2].bg, buffer.content[3].bg);
}

#[test]
fn local_branch_with_a_gone_upstream_is_marked() {
    let mut app = App::new(synthetic_graph(), vec![], None);
    app.bg = Some(Color::Rgb(0, 0, 0));
    app.graph.branch_tracking.push(BranchTracking {
        branch: "main".into(),
        upstream: "origin/main".into(),
        ahead: 0,
        behind: 0,
        gone: true,
    });
    app.rebuild_graph_indexes();
    let row = app.render_row(&app.rows[0], 100).to_string();
    assert!(
        row.contains("main ✗"),
        "gone upstream marker missing from branch label: {row}"
    );
}

#[test]
fn historical_graph_details_debounce_until_navigation_pauses() {
    let mut app = App::new(synthetic_graph(), Vec::new(), None);
    app.select_graph_index(1);

    assert_eq!(app.historical_commit.as_deref(), Some("l"));
    assert!(app.details_loading);
    assert!(app.graph_details_deadline.is_some());
    assert!(app.status.is_empty());
    assert!(app.diff_lines.is_empty());

    let first_deadline = app.graph_details_deadline.unwrap();
    app.select_graph_index(2);
    assert_eq!(app.historical_commit.as_deref(), Some("r"));
    assert!(
        app.graph_details_deadline.unwrap() > first_deadline,
        "moving again should reset the details debounce"
    );
}

#[test]
fn normal_diff_keeps_green_and_red() {
    assert_eq!(diff_color(DiffKind::Added), Color::LightGreen);
    assert_eq!(diff_color(DiffKind::Removed), Color::LightRed);
    assert_eq!(
        diff_background(DiffKind::Added),
        Some(Color::Rgb(38, 56, 43))
    );
    assert_eq!(
        diff_background(DiffKind::Removed),
        Some(Color::Rgb(70, 44, 49))
    );
}

#[test]
fn selected_hunk_highlight_preserves_added_and_removed_diff_backgrounds() {
    let parsed =
        parse_diff("@@ -1,2 +1,2 @@\n context\n-old\n+new\n@@ -8 +8 @@\n-last old\n+last new\n");
    let mut rendered = render_diff(&parsed, DiffMode::Unified, 60, "file.txt", 3, 0, true);
    mark_selected_diff_hunk(&mut rendered, 0);

    let context = rendered
        .iter()
        .find(|line| line.to_string().contains("context"))
        .unwrap();
    assert_eq!(context.spans[1].style.bg, Some(Color::Rgb(45, 50, 65)));
    let removed = rendered
        .iter()
        .find(|line| line.to_string().contains("-old"))
        .unwrap();
    assert_eq!(removed.spans[1].style.bg, Some(Color::Rgb(70, 44, 49)));
    let added = rendered
        .iter()
        .find(|line| line.to_string().contains("+new"))
        .unwrap();
    assert_eq!(added.spans[1].style.bg, Some(Color::Rgb(38, 56, 43)));
    let second_hunk = rendered
        .iter()
        .find(|line| line.to_string().contains("last old"))
        .unwrap();
    assert!(!second_hunk
        .spans
        .iter()
        .any(|span| { span.style.bg == Some(Color::Rgb(45, 50, 65)) }));
}

#[test]
fn inline_emphasis_skips_unrelated_line_pairs() {
    let (old, new) = inline_change_ranges(
        "Focus::Graph => {",
        "// The commit-details pane is always highlighted for the",
    );
    assert!(
        old.is_empty() && new.is_empty(),
        "unrelated lines should not get token-level emphasis"
    );
}

#[test]
fn inline_emphasis_marks_whole_tokens() {
    let (old, new) = inline_change_ranges("Focus::Status", "Focus::Details");
    assert_eq!(old, vec![(7, 13)], "`Status` is emphasized as one token");
    assert_eq!(new, vec![(7, 14)], "`Details` is emphasized as one token");

    let (old, new) = inline_change_ranges("a == b", "a != b");
    assert_eq!(old, vec![(2, 4)], "`==` is emphasized as one token");
    assert_eq!(new, vec![(2, 4)], "`!=` is emphasized as one token");
}

#[test]
fn replaced_lines_pair_by_position_when_line_numbers_shift() {
    let parsed = parse_diff("@@ -10 +20 @@\n-let x = Graph;\n+let x = Diff;\n");
    let rendered = render_diff(&parsed, DiffMode::Unified, 60, "file.txt", 3, 0, true);
    let emphasized = |color: Color| {
        rendered
            .iter()
            .flat_map(|line| line.spans.iter())
            .filter(|span| span.style.bg == Some(color))
            .map(|span| span.content.to_string())
            .collect::<String>()
    };
    assert!(
        emphasized(Color::Rgb(107, 60, 66)).contains("Graph"),
        "removed `Graph` should be emphasized despite the shifted line number"
    );
    assert!(
        emphasized(Color::Rgb(54, 91, 60)).contains("Diff"),
        "added `Diff` should be emphasized despite the shifted line number"
    );
}

#[test]
fn unified_diff_keeps_removed_lines_before_added_lines() {
    let parsed = parse_diff("@@ -1,3 +1,3 @@\n-a\n-b\n-c\n+x\n+y\n+z\n");
    let rows = diff_layout(&parsed, DiffMode::Unified);
    let order: Vec<&str> = rows
        .iter()
        .map(|row| match row {
            DiffRow::Unified { index, .. } => parsed[*index].text.as_str(),
            DiffRow::Side { .. } => unreachable!("unified layout returned a side row"),
        })
        .collect();
    assert_eq!(
        order,
        ["@@ -1,3 +1,3 @@", "-a", "-b", "-c", "+x", "+y", "+z"]
    );
}

#[test]
fn skip_columns_drops_display_columns() {
    assert_eq!(skip_columns("abcdef", 0), "abcdef");
    assert_eq!(skip_columns("abcdef", 2), "cdef");
    assert_eq!(skip_columns("abcdef", 6), "");
    assert_eq!(skip_columns("abcdef", 9), "");
    assert_eq!(skip_columns("héllo", 2), "llo");
}

#[test]
fn diff_panning_is_clamped_to_content_width() {
    let mut app = App::new(synthetic_graph(), Vec::new(), None);
    app.diff_area = Rect::new(0, 0, 40, 6);
    app.diff_number_width = 3;

    app.set_diff_lines(parse_diff("@@ -1 +1 @@\n-short\n+short\n"));
    app.pan_diff_horizontal(4);
    assert_eq!(app.diff_scroll_x, 0, "short lines never need panning");

    let long = "x".repeat(200);
    app.set_diff_lines(parse_diff(&format!("@@ -1 +1 @@\n-{long}\n+{long}\n")));
    app.pan_diff_horizontal(4);
    assert_eq!(app.diff_scroll_x, 4);
    for _ in 0..200 {
        app.pan_diff_horizontal(4);
    }
    let clamped = app.diff_scroll_x;
    assert!(clamped > 4, "a long line should keep panning");
    app.pan_diff_horizontal(4);
    assert_eq!(
        app.diff_scroll_x, clamped,
        "panning clamps at the widest line"
    );
    app.pan_diff_horizontal(-1000);
    assert_eq!(app.diff_scroll_x, 0, "panning back reaches the left edge");
}

#[test]
fn large_diffs_still_syntax_highlight_their_visible_rows() {
    // Well past the old 2,000-line cutoff that disabled highlighting entirely.
    let mut diff = String::from("@@ -1,5000 +1,5000 @@\n");
    for i in 0..5_000 {
        diff.push_str(&format!(
            " fn function_{i}(value: usize) -> usize {{ value }}\n"
        ));
    }
    let lines = parse_diff(&diff);
    assert!(lines.len() > 5_000);

    let row = DiffRow::Unified {
        index: 2,
        partner: None,
    };
    let highlighted = render_diff_row(&lines, row, 80, "big.rs", 4, 0, true);
    let plain = render_diff_row(&lines, row, 80, "big.rs", 4, 0, false);
    assert!(
        highlighted
            .spans
            .iter()
            .any(|span| matches!(span.style.fg, Some(Color::Rgb(..)))),
        "a visible row of a large diff should be syntax highlighted"
    );
    assert!(
        !plain
            .spans
            .iter()
            .any(|span| matches!(span.style.fg, Some(Color::Rgb(..)))),
        "the plain fallback should use diff colors, not syntax colors"
    );
}

#[test]
fn hunk_wrap_keeps_diff_scroll_inside_the_rendered_viewport() {
    let mut app = App::new(synthetic_graph(), Vec::new(), None);
    app.diff_area = Rect::new(0, 0, 60, 6);
    app.set_diff_lines(parse_diff(
        "@@ -1 +1 @@\n-first\n+first changed\n\
             context 1\n context 2\n context 3\n context 4\n context 5\n\
             @@ -10 +10 @@\n-last\n+last changed\n",
    ));

    app.move_diff_hunk(1);
    assert_eq!(app.selected_diff_hunk, 1);
    app.move_diff_hunk(1);
    assert_eq!(
        app.selected_diff_hunk, 0,
        "moving down from the last hunk wraps to the first"
    );
    assert_eq!(
        app.diff_scroll, 0,
        "wrapped hunk should render at the top without an overscroll frame"
    );
}

#[test]
fn hunk_navigation_scrolls_to_the_adjacent_hunk() {
    let mut app = App::new(synthetic_graph(), Vec::new(), None);
    app.diff_area = Rect::new(0, 0, 60, 4);
    app.set_diff_lines(parse_diff(
        "@@ -1 +1 @@\n-first\n+first changed\n\
             context 1\n context 2\n\
             @@ -10 +10 @@\n-second\n+second changed\n\
             @@ -20 +20 @@\n-third\n+third changed\n",
    ));

    // The three hunk headers land on rendered rows 0, 5 and 8.
    assert_eq!(app.diff_scroll, 0);
    app.jump_diff_hunk(1);
    assert_eq!(app.diff_scroll, 5, "`]` jumps to the next hunk header");
    app.jump_diff_hunk(1);
    assert_eq!(app.diff_scroll, 8, "`]` jumps to the last hunk header");
    app.jump_diff_hunk(1);
    assert_eq!(
        app.diff_scroll, 0,
        "`]` from the last hunk wraps to the first"
    );
    app.jump_diff_hunk(-1);
    assert_eq!(
        app.diff_scroll, 8,
        "`[` from the first hunk wraps to the last"
    );
}

#[test]
fn only_conflicting_commit_shas_use_ours_blue_and_theirs_yellow() {
    let mut app = App::new(synthetic_graph(), Vec::new(), None);
    app.conflict_commits = Some(ConflictCommits {
        ours: "m".into(),
        theirs: "r".into(),
        base: Some("b".into()),
    });
    for row in &app.rows {
        let id = &app.graph.commits[row.commit_index].id;
        let color = app.render_row(row, 50).spans.last().unwrap().style.fg;
        let expected = if id == "m" {
            Color::LightBlue
        } else if id == "r" {
            Color::LightYellow
        } else if id == "b" {
            Color::LightMagenta
        } else {
            Color::DarkGray
        };
        assert_eq!(color, Some(expected), "SHA color for {id}");
    }
}

#[test]
fn conflict_sides_get_distinct_colors_even_on_one_lane() {
    let mut app = App::new(synthetic_graph(), Vec::new(), None);
    assert_eq!(app.graph_lane_color("m"), app.graph_lane_color("l"));
    app.conflict_commits = Some(ConflictCommits {
        ours: "m".into(),
        theirs: "l".into(),
        base: Some("b".into()),
    });
    let (ours, theirs) = app.conflict_colors().unwrap();
    assert_eq!(ours, Color::LightBlue);
    assert_eq!(theirs, Color::LightYellow);
    assert_eq!(app.conflict_commit_color("m"), Some(ours));
    assert_eq!(app.conflict_commit_color("l"), Some(theirs));
    assert_eq!(app.conflict_commit_color("b"), Some(Color::LightMagenta));
    assert_eq!(app.conflict_commit_color("r"), None);
}

#[test]
fn ours_sha_stays_blue_when_it_is_also_the_merge_base() {
    let mut app = App::new(synthetic_graph(), Vec::new(), None);
    app.conflict_commits = Some(ConflictCommits {
        ours: "m".into(),
        theirs: "r".into(),
        base: Some("m".into()),
    });

    assert_eq!(app.conflict_commit_color("m"), Some(Color::LightBlue));
    assert_eq!(app.conflict_commit_color("r"), Some(Color::LightYellow));
}

#[test]
fn conflict_diff_tracks_ours_and_theirs_commit_colors() {
    let diff = "Conflict stages for file.txt (ours = current base; theirs = incoming commit)\n\
Diff: base → ours (current base)\n@@ -1 +1 @@\n-base\n+ours\n\
Diff: base → theirs (incoming commit)\n@@ -1 +1 @@\n-base\n+theirs\n\
Diff: ours → theirs\n@@ -1 +1 @@\n-ours\n+theirs\n";
    let lines = parse_diff(diff);
    let rendered = render_conflict_diff(
        &lines,
        "file.txt",
        3,
        Color::LightBlue,
        Color::LightYellow,
        true,
    );
    let color_for = |text: &str, occurrence: usize| {
        rendered
            .iter()
            .filter(|line| line.to_string().contains(text))
            .nth(occurrence)
            .unwrap()
            .spans[1]
            .style
    };
    assert_eq!(color_for("+ours", 0).fg, Some(Color::LightBlue));
    assert_eq!(color_for("+theirs", 0).fg, Some(Color::LightYellow));
    assert_eq!(color_for("-ours", 0).fg, Some(Color::LightBlue));
    assert_eq!(color_for("+theirs", 1).fg, Some(Color::LightYellow));
    assert_eq!(color_for("+theirs", 0).bg, Some(Color::Reset));
    assert_eq!(diff_color(DiffKind::Added), Color::LightGreen);
    assert_eq!(diff_color(DiffKind::Removed), Color::LightRed);
}

#[test]
fn selected_conflict_diff_uses_blue_and_yellow_commit_colors() {
    let mut app = App::new(
        synthetic_graph(),
        vec![StatusEntry {
            original_path: None,
            path: "file.txt".into(),
            index: 'U',
            worktree: 'U',
        }],
        None,
    );
    app.conflict_commits = Some(ConflictCommits {
        ours: "m".into(),
        theirs: "r".into(),
        base: Some("b".into()),
    });
    app.set_diff_lines(parse_diff(
        "Diff: ours → theirs\n@@ -1 +1 @@\n-ours\n+theirs\n",
    ));
    let ours = Color::LightBlue;
    let theirs = Color::LightYellow;
    let lines = render_conflict_diff(
        &app.diff_lines,
        "",
        app.diff_number_width,
        ours,
        theirs,
        true,
    );
    let removed = lines
        .iter()
        .find(|line| line.to_string().contains("-ours"))
        .unwrap();
    let added = lines
        .iter()
        .find(|line| line.to_string().contains("+theirs"))
        .unwrap();
    assert_eq!(removed.spans[1].style.fg, Some(ours));
    assert_eq!(added.spans[1].style.fg, Some(theirs));
}

fn render_full_app(app: &mut App, width: u16, height: u16) -> String {
    let backend = TestBackend::new(width, height);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|frame| app.draw(frame)).unwrap();
    let buffer = terminal.backend().buffer().clone();
    let columns = buffer.area.width as usize;
    buffer
        .content()
        .chunks(columns)
        .map(|row| row.iter().map(|cell| cell.symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

fn large_resolver_app(count: usize) -> App {
    let mut base = String::new();
    let mut ours = String::new();
    let mut theirs = String::new();
    let mut working = String::new();
    for index in 0..count {
        let line = format!("let value_{index} = compute({index}, \"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ\");\n");
        base.push_str(&line);
        if index == count / 4 || index == count * 3 / 4 {
            let our_line = format!("ours at {index}\n");
            let their_line = format!("theirs at {index}\n");
            ours.push_str(&our_line);
            theirs.push_str(&their_line);
            working.push_str(&format!(
                "<<<<<<< HEAD\n{our_line}=======\n{their_line}>>>>>>> incoming\n"
            ));
        } else {
            ours.push_str(&line);
            theirs.push_str(&line);
            working.push_str(&line);
        }
    }
    let mut app = App::new(
        GraphModel::default(),
        vec![StatusEntry {
            original_path: None,
            path: "large.rs".into(),
            index: 'U',
            worktree: 'U',
        }],
        None,
    );
    app.three_way_view = Some(ThreeWayView::new(
        "large.rs".into(),
        crate::backend::ConflictVersions {
            base: Some(base.into_bytes()),
            ours: Some(ours.into_bytes()),
            theirs: Some(theirs.into_bytes()),
            working: Some(working.into_bytes()),
        },
    ));
    app.focus = Focus::Diff;
    app.graph_visible = false;
    app
}

#[test]
fn resolver_hunk_navigation_jumps_to_visible_conflicts_and_highlights_them() {
    let mut app = large_resolver_app(1_000);
    render_full_app(&mut app, 120, 40);
    assert!(app.move_conflict_hunk(1));
    let screen = render_full_app(&mut app, 120, 40);
    assert!(screen.contains("Hunk 2/2"));
    assert!(screen.contains("ours at 750"), "{screen}");
    assert!(screen.contains("theirs at 750"), "{screen}");
    let view = app.three_way_view.as_ref().unwrap();
    assert!(view.scroll_y > 700);
    assert!(view.active_range().contains(&(view.scroll_y + 2)));
    app.move_conflict_hunk(1);
    let screen = render_full_app(&mut app, 120, 40);
    assert!(screen.contains("ours at 250"));
    assert!(screen.contains("Hunk 1/2"));
}

#[test]
fn resolver_scrolling_preserves_wheel_delta_and_uses_one_viewport_bound() {
    let mut app = large_resolver_app(200);
    render_full_app(&mut app, 80, 24);
    app.three_way_view.as_mut().unwrap().scroll_y = 0;
    let (x, y) = (app.diff_area.x + 1, app.diff_area.y + 2);
    app.handle_mouse_scroll(x, y, 8);
    assert_eq!(app.three_way_view.as_ref().unwrap().scroll_y, 8);
    app.handle_key(KeyEvent::from(KeyCode::Down));
    assert_eq!(app.three_way_view.as_ref().unwrap().scroll_y, 9);
    let page = app
        .three_way_view
        .as_ref()
        .unwrap()
        .viewport_height
        .saturating_sub(1);
    app.page_focus(1);
    assert_eq!(app.three_way_view.as_ref().unwrap().scroll_y, 9 + page);
    let view = app.three_way_view.as_mut().unwrap();
    view.scroll_y = usize::MAX;
    view.clamp_scroll();
    let end = view.rows.len() - view.viewport_height;
    assert_eq!(view.scroll_y, end);
    app.handle_mouse_scroll(x, y, 8);
    app.page_focus(1);
    app.handle_key(KeyEvent::from(KeyCode::Down));
    assert_eq!(app.three_way_view.as_ref().unwrap().scroll_y, end);
}

#[test]
fn resolver_preview_pans_all_three_columns_and_keeps_fixed_line_numbers() {
    let mut app = large_resolver_app(100);
    let view = app.three_way_view.as_mut().unwrap();
    let candidate = replace_conflict_hunk(
        &String::from_utf8_lossy(&view.working),
        0,
        ConflictSide::Theirs,
    )
    .unwrap();
    view.preview(
        ConflictResolution::Content(candidate.into_bytes()),
        ConflictSide::Theirs,
    );
    view.scroll_y = 0;
    let before = render_full_app(&mut app, 120, 40);
    app.handle_key(KeyEvent::from(KeyCode::Right));
    assert_eq!(app.three_way_view.as_ref().unwrap().scroll_x, 4);
    let after = render_full_app(&mut app, 120, 40);
    let result_start = before
        .lines()
        .position(|line| line.contains("Result — Preview"))
        .unwrap();
    assert_ne!(
        before.lines().take(result_start).collect::<Vec<_>>(),
        after.lines().take(result_start).collect::<Vec<_>>()
    );
    assert_ne!(
        before.lines().skip(result_start).collect::<Vec<_>>(),
        after.lines().skip(result_start).collect::<Vec<_>>()
    );
    assert!(before.contains("  1 "));
    assert!(after.contains("  1 "));
}

#[test]
fn resolver_render_cache_is_bounded_by_visible_rows_and_survives_unchanged_refreshes() {
    let mut app = large_resolver_app(10_000);
    render_full_app(&mut app, 120, 40);
    let cached = app
        .three_way_view
        .as_ref()
        .unwrap()
        .line_cache
        .borrow()
        .len();
    assert!(
        cached > 0 && cached < 100,
        "only visible cells should be highlighted, got {cached}"
    );
    render_full_app(&mut app, 120, 40);
    assert_eq!(
        app.three_way_view
            .as_ref()
            .unwrap()
            .line_cache
            .borrow()
            .len(),
        cached
    );
    for _ in 0..20 {
        app.three_way_view.as_mut().unwrap().scroll_by(8);
        render_full_app(&mut app, 120, 40);
        assert!(
            app.three_way_view
                .as_ref()
                .unwrap()
                .line_cache
                .borrow()
                .len()
                <= 512
        );
    }
    let (_directory, mut app) = review_app("conflict");
    render_full_app(&mut app, 120, 40);
    let baseline = app.three_way_view.as_ref().unwrap().rows.clone();
    let cached = app
        .three_way_view
        .as_ref()
        .unwrap()
        .line_cache
        .borrow()
        .len();
    app.refresh_diff();
    assert!(std::sync::Arc::ptr_eq(
        &baseline,
        &app.three_way_view.as_ref().unwrap().rows
    ));
    assert_eq!(
        app.three_way_view
            .as_ref()
            .unwrap()
            .line_cache
            .borrow()
            .len(),
        cached
    );
}

#[test]
fn resolver_commands_remain_local_when_a_historical_commit_is_selected() {
    let (_directory, mut app) = review_app("conflict");
    app.select_graph_index(1);
    assert!(app.historical_commit.is_some());
    app.focus = Focus::Diff;
    assert!(app
        .panel_commands()
        .iter()
        .any(|entry| entry.id == CommandId::Conflict(ConflictSide::Theirs)));
    open_filtered_commands(&mut app, "previewtheirs");
    app.handle_key(KeyEvent::from(KeyCode::Enter));
    assert!(app.three_way_view.as_ref().unwrap().result_preview);
    assert!(app
        .panel_commands()
        .iter()
        .any(|entry| entry.id == CommandId::ConfirmConflict));
}

#[test]
fn resolver_compact_layout_keeps_controls_and_more_result_context_visible() {
    let mut app = large_resolver_app(100);
    app.graph_visible = true;
    let screen = render_full_app(&mut app, 80, 24);
    assert!(app.staging_area.height <= 6);
    assert!(app.three_way_view.as_ref().unwrap().viewport_height >= 5);
    assert!(screen.contains("1 ours") && screen.contains("2 theirs"));
    app.graph_visible = false;
    render_full_app(&mut app, 80, 24);
    assert_eq!(app.staging_area.height, 3);
    assert!(app.three_way_view.as_ref().unwrap().viewport_height >= 6);
    app.maximized = true;
    render_full_app(&mut app, 80, 24);
    assert!(app.three_way_view.as_ref().unwrap().viewport_height >= 8);
}

#[test]
fn conflict_preview_uses_one_aligned_grid_and_preserves_working_contents() {
    let versions = crate::backend::ConflictVersions {
        base: Some(b"base\n".to_vec()),
        ours: Some(b"ours\n".to_vec()),
        theirs: Some(b"theirs\n".to_vec()),
        working: Some(b"<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> feature\n".to_vec()),
    };
    let mut view = ThreeWayView::new("file.txt".into(), versions);
    let original = view.working.clone();
    view.preview(
        ConflictResolution::Content(b"theirs\n".to_vec()),
        ConflictSide::Theirs,
    );
    assert_eq!(view.working, original);
    assert_eq!(view.rows[0].ours.as_ref().unwrap().text, "ours");
    assert_eq!(view.rows[0].theirs.as_ref().unwrap().text, "theirs");
    assert_eq!(view.rows[0].result.as_ref().unwrap().text, "theirs");
    assert_eq!(view.rows[0].result.as_ref().unwrap().number, 1);
    view.cancel_preview();
    assert!(std::sync::Arc::ptr_eq(&view.rows, &view.working_rows));
}

#[test]
fn graph_hidden_layout_keeps_a_full_width_diff_and_stable_boundary() {
    let mut app = App::new(
        synthetic_graph(),
        vec![
            StatusEntry {
                original_path: None,
                path: "a.txt".into(),
                index: ' ',
                worktree: 'M',
            },
            StatusEntry {
                original_path: None,
                path: "b.txt".into(),
                index: 'M',
                worktree: ' ',
            },
        ],
        None,
    );
    app.graph_visible = false;
    for (width, height) in [(80, 24), (120, 40), (24, 8)] {
        render_full_app(&mut app, width, height);
        assert_eq!(app.diff_area.width, width);
        assert_eq!(app.diff_area.y, app.staging_area.bottom());
        let [unstaged, staged] = app.staging_panes(app.staging_area);
        assert_eq!(unstaged.y, staged.y);
        assert_eq!(unstaged.right(), staged.x);
        let boundary = app.diff_area.y;
        app.staged_indices.clear();
        render_full_app(&mut app, width, height);
        assert_eq!(app.diff_area.y, boundary);
        app.refresh_status_indices();
    }
    app.historical_commit = Some("m".into());
    render_full_app(&mut app, 120, 40);
    assert_eq!(app.staging_area.y, app.details_area.y);
    assert_eq!(app.staging_area.right(), app.details_area.x);
    assert_eq!(app.details_area.bottom(), app.diff_area.y);
}

#[test]
fn hidden_graph_tab_order_follows_the_lists_then_diff_and_skips_empty_lists() {
    let mut app = App::new(
        synthetic_graph(),
        vec![
            StatusEntry {
                original_path: None,
                path: "a.txt".into(),
                index: ' ',
                worktree: 'M',
            },
            StatusEntry {
                original_path: None,
                path: "b.txt".into(),
                index: 'M',
                worktree: ' ',
            },
        ],
        None,
    );
    app.graph_visible = false;
    app.focus = Focus::Status;
    app.status_section = StatusSection::Unstaged;
    app.cycle_panel_focus(true);
    assert_eq!(
        (app.focus, app.status_section),
        (Focus::Status, StatusSection::Staged)
    );
    app.cycle_panel_focus(true);
    assert_eq!(app.focus, Focus::Diff);
    app.cycle_panel_focus(false);
    assert_eq!(
        (app.focus, app.status_section),
        (Focus::Status, StatusSection::Staged)
    );
    app.staged_indices.clear();
    app.focus = Focus::Diff;
    app.cycle_panel_focus(true);
    assert_eq!(
        (app.focus, app.status_section),
        (Focus::Status, StatusSection::Unstaged)
    );
    app.cycle_panel_focus(true);
    assert_eq!(app.focus, Focus::Diff);
    app.historical_commit = Some("m".into());
    app.focus = Focus::Status;
    app.cycle_panel_focus(true);
    assert_eq!(app.focus, Focus::Details);
    app.cycle_panel_focus(true);
    assert_eq!(app.focus, Focus::Diff);
}

#[test]
fn maximizing_and_graph_toggles_preserve_diff_state() {
    let mut app = App::new(
        synthetic_graph(),
        vec![StatusEntry {
            original_path: None,
            path: "a.txt".into(),
            index: ' ',
            worktree: 'M',
        }],
        None,
    );
    app.focus = Focus::Diff;
    app.diff_scroll = 4;
    app.diff_scroll_x = 8;
    app.diff_mode = DiffMode::SideBySide;
    app.handle_key(KeyEvent::from(KeyCode::Char('g')));
    assert_eq!(app.diff_scroll, 4);
    assert_eq!(app.diff_scroll_x, 8);
    assert_eq!(app.diff_mode, DiffMode::SideBySide);
    app.handle_key(KeyEvent::from(KeyCode::Char('z')));
    render_full_app(&mut app, 120, 40);
    assert_eq!(app.diff_area, Rect::new(0, 1, 120, 38));
    assert!(app.staging_area.is_empty());
    app.handle_key(KeyEvent::from(KeyCode::Char('z')));
    render_full_app(&mut app, 120, 40);
    assert!(!app.staging_area.is_empty());
    assert_eq!(app.diff_mode, DiffMode::SideBySide);
}

#[test]
fn help_overlay_clears_the_panels_behind_it() {
    let mut app = App::new(synthetic_graph(), Vec::new(), None);
    app.handle_key(KeyEvent::from(KeyCode::Char('?')));
    assert!(app.help_popup);
    let screen = render_full_app(&mut app, 120, 40);
    assert!(
        screen.contains("Help — keys"),
        "help box expected:\n{screen}"
    );
    assert!(
        !screen.contains("┌Graph") && !screen.contains("Tab focus"),
        "the panels behind the help overlay should be cleared:\n{screen}"
    );
}

#[test]
fn file_rows_hide_unknown_diff_totals() {
    let mut app = App::new(
        synthetic_graph(),
        vec![StatusEntry {
            original_path: None,
            path: "changed.txt".into(),
            index: ' ',
            worktree: 'M',
        }],
        None,
    );
    app.focus = Focus::Status;
    app.refresh_status_indices();
    // No `diff_stats` entry yet: the async totals have not arrived.
    let screen = render_full_app(&mut app, 120, 40);
    assert!(screen.contains("changed.txt"));
    assert!(
        !screen.contains("+0 -0"),
        "unknown totals should render blank, not zero:\n{screen}"
    );
}

#[test]
fn conflicts_do_not_enable_commit_actions() {
    let mut app = App::new(
        synthetic_graph(),
        vec![StatusEntry {
            original_path: None,
            path: "a.txt".into(),
            index: 'U',
            worktree: 'U',
        }],
        None,
    );
    assert!(
        !app.commit_actions_available(),
        "an unresolved conflict is not a staged change"
    );
    app.local_status = vec![StatusEntry {
        original_path: None,
        path: "a.txt".into(),
        index: 'M',
        worktree: ' ',
    }];
    assert!(app.commit_actions_available());
}

#[test]
fn conflicted_files_advertise_conflict_keys_instead_of_staging() {
    let mut app = App::new(
        synthetic_graph(),
        vec![StatusEntry {
            original_path: None,
            path: "a.txt".into(),
            index: 'U',
            worktree: 'U',
        }],
        None,
    );
    app.focus = Focus::Status;
    app.status_section = StatusSection::Unstaged;
    app.selected_status = 0;
    app.refresh_status_indices();
    let screen = render_full_app(&mut app, 120, 40);
    assert!(
        screen.contains("1/2 preview side"),
        "conflict keys expected:\n{screen}"
    );
    assert!(
        !screen.contains("Space stage") && !screen.contains("x discard"),
        "a conflicted file must not advertise staging keys:\n{screen}"
    );
}

#[test]
fn three_way_rows_align_independent_insertions_and_replacements() {
    let versions = crate::backend::ConflictVersions {
        base: Some(b"first\nshared\nlast\n".to_vec()),
        ours: Some(b"first\nours\nextra ours\nlast\n".to_vec()),
        theirs: Some(b"first\nshared\nlast\nextra theirs\n".to_vec()),
        working: None,
    };
    let rows = three_way_rows(&versions);
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[0].base.as_ref().unwrap().text, "first");
    assert_eq!(rows[1].ours.as_ref().unwrap().text, "ours");
    assert_eq!(rows[1].theirs.as_ref().unwrap().text, "shared");
    assert!(rows[2].base.is_none());
    assert_eq!(rows[2].ours.as_ref().unwrap().text, "extra ours");
    assert!(rows[2].theirs.is_none());
    assert_eq!(rows[3].base.as_ref().unwrap().text, "last");
    assert_eq!(rows[4].theirs.as_ref().unwrap().text, "extra theirs");
    assert_eq!(rows[4].theirs.as_ref().unwrap().number, 4);
}

#[test]
fn three_way_rows_show_missing_conflict_stages_without_collapsing_columns() {
    let versions = crate::backend::ConflictVersions {
        base: Some(b"original\n".to_vec()),
        ours: None,
        theirs: Some(b"incoming\n".to_vec()),
        working: None,
    };
    let rows = three_way_rows(&versions);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].base.as_ref().unwrap().text, "original");
    assert!(rows[0].ours.is_none());
    assert_eq!(rows[0].theirs.as_ref().unwrap().text, "incoming");
}

#[test]
fn conflict_hunks_can_be_selected_independently() {
    let conflicted = "before\n<<<<<<< ours\nours one\n||||||| base\nbase one\n=======\ntheirs one\n>>>>>>> theirs\nbetween\n<<<<<<< ours\nours two\n=======\ntheirs two\n>>>>>>> theirs\nafter\n";
    let hunks = conflict_hunks(conflicted);
    assert_eq!(hunks.len(), 2);
    assert_eq!(hunks[0].ours, "ours one\n");
    assert_eq!(hunks[0].base.as_deref(), Some("base one\n"));
    assert_eq!(hunks[0].theirs, "theirs one\n");

    let first = replace_conflict_hunk(conflicted, 0, ConflictSide::Theirs).unwrap();
    assert_eq!(conflict_hunks(&first).len(), 1);
    assert!(first.contains("theirs one\nbetween\n<<<<<<< ours\n"));
    let second = replace_conflict_hunk(&first, 0, ConflictSide::Ours).unwrap();
    assert!(conflict_hunks(&second).is_empty());
    assert_eq!(second, "before\ntheirs one\nbetween\nours two\nafter\n");
}

#[test]
fn three_way_columns_fit_their_terminal_cell_width() {
    let cell = ThreeWayCell {
        number: 1234,
        text: "漢字 and more text".into(),
    };
    let line = three_way_column(Some(&cell), None, "file.txt", 12, 0, Color::LightBlue, 4);
    assert_eq!(line.width(), 12);
    assert_eq!(Line::from(fit_to_cells("漢字 and more text", 5)).width(), 5);
    let panned = three_way_column(Some(&cell), None, "file.txt", 12, 1, Color::LightBlue, 5);
    assert!(
        panned.to_string().starts_with("1234  字"),
        "wide glyphs must preserve partial-column padding: {panned:?}"
    );
}

#[test]
fn three_way_source_columns_use_syntax_colors() {
    let cell = ThreeWayCell {
        number: 1,
        text: "fn main() { let count = 3; }".into(),
    };
    let line = three_way_column(
        Some(&cell),
        None,
        "src/main.rs",
        80,
        0,
        Color::LightMagenta,
        4,
    );
    let syntax_colors = line
        .spans
        .iter()
        .skip(1)
        .filter_map(|span| span.style.fg)
        .collect::<HashSet<_>>();
    assert!(
        syntax_colors.len() > 1,
        "expected token-level source colors: {line:?}"
    );
}

#[test]
fn repository_header_reports_head_and_count() {
    let app = App::new(synthetic_graph(), vec![], None);
    let text = app.repository_header(120).to_string();
    assert!(text.contains("main"), "status shows branch: {text}");
    assert!(text.contains("4 commits"), "status shows count: {text}");
}

#[test]
fn scrolling_reveals_later_rows() {
    let mut app = App::new(synthetic_graph(), vec![], None);
    app.bg = Some(Color::Rgb(0, 0, 0));
    app.scroll_y = 2;
    // height 3 -> 2 graph lines + status; only 2 of 4 rows fit
    let text = render(&mut app, 50, 3);
    assert!(text[0].starts_with("│ ● right"));
    assert!(text[1].starts_with(&format!("●─╯ {PILL_LEFT} {TAG_GLYPH} v1 {PILL_RIGHT} base")));
}

#[test]
fn explicit_pill_foreground_is_readable_against_its_fill() {
    let mut app = App::new(synthetic_graph(), vec![], None);
    app.bg = Some(Color::Rgb(0, 0, 0));
    let backend = TestBackend::new(50, 8);
    let mut terminal = Terminal::new(backend).unwrap();
    let row = app.render_row(&app.rows[0], 50);
    terminal
        .draw(|f| f.render_widget(Paragraph::new(vec![row]), f.area()))
        .unwrap();
    let buffer = terminal.backend().buffer().clone();

    let main_column = (0..buffer.area.width)
        .find(|&column| buffer.cell((column, 0)).unwrap().symbol() == "m")
        .expect("main label cell");
    let cell = buffer.cell((main_column, 0)).expect("main label cell");
    // Choose readable text against the actual fill rather than relying on
    // terminal contrast correction, which may treat icons differently.
    let nc = app.rows[0].node_col.unwrap();
    let lane = PALETTE[app.rows[0].colors[nc] % PALETTE.len()];
    assert_eq!(cell.style().fg, Some(Color::Rgb(255, 255, 255)));
    assert_eq!(
        cell.style().bg,
        Some(presentation::pill_fill_color(lane, &app.terminal_palette))
    );
    assert!(!cell.style().add_modifier.contains(Modifier::REVERSED));
}

#[test]
fn neutral_graph_selection_preserves_pills_and_monochrome_emphasis() {
    for (background, no_color) in [
        (Color::Rgb(28, 32, 41), false),
        (Color::Rgb(250, 251, 252), false),
        (Color::Rgb(28, 32, 41), true),
    ] {
        for active in [false, true] {
            let mut app = App::new(synthetic_graph(), vec![], None);
            app.bg = Some(background);
            app.no_color = no_color;
            app.focus = if active { Focus::Graph } else { Focus::Diff };
            let mut line = app.render_row(&app.rows[0], 60);
            app.style_graph_selection(&mut line, active);
            let mut terminal = Terminal::new(TestBackend::new(60, 1)).unwrap();
            terminal
                .draw(|frame| {
                    frame.render_widget(Paragraph::new(vec![line]), frame.area());
                    app.apply_terminal_theme(frame.buffer_mut());
                })
                .unwrap();
            let buffer = terminal.backend().buffer();
            let text = (0..60)
                .map(|x| buffer.cell((x, 0)).unwrap().symbol())
                .collect::<String>();
            let cap_column = text.chars().position(|ch| ch == PILL_LEFT).unwrap() as u16;
            let cap = buffer.cell((cap_column, 0)).unwrap();
            let label = buffer.cell((cap_column + 2, 0)).unwrap();
            let expected_bg = if no_color {
                Color::Reset
            } else {
                app.selection_style(active).bg.unwrap()
            };
            assert_eq!(cap.bg, expected_bg);
            assert_eq!(cap.fg, label.bg);
            assert_eq!(buffer.cell((59, 0)).unwrap().bg, expected_bg);
            assert!(!cap.modifier.contains(Modifier::REVERSED));
            if !no_color {
                assert_ne!(label.fg, label.bg);
            }
            let summary_column = text[..text.find("merge").unwrap()].chars().count() as u16;
            let summary = buffer.cell((summary_column, 0)).unwrap();
            assert_eq!(
                summary.modifier.contains(Modifier::BOLD),
                active || no_color
            );
            assert_eq!(
                summary.modifier.contains(Modifier::UNDERLINED),
                active && no_color
            );
        }
    }
}

#[test]
fn formats_dates_in_commit_timezone() {
    // epoch +0h
    assert_eq!(fmt_date(0, 0), "1970-01-01");
    assert_eq!(fmt_date(4, 0), "1970-01-01");
    // known recent date: 2026-08-05T00:00:00Z
    let ts = 1785888000;
    assert_eq!(fmt_date(ts, 0), "2026-08-05");
    // +02:00 offset shifts into the next day
    assert_eq!(fmt_date(ts, 2 * 3600), "2026-08-05");
    // -02:00 offset shifts into the previous day
    assert_eq!(fmt_date(ts, -2 * 3600), "2026-08-04");
}

#[test]
fn truncates_with_ellipsis() {
    assert_eq!(truncate("abc", 5), "abc");
    assert_eq!(truncate("abcdef", 5), "abcd…");
    assert_eq!(truncate("abcdef", 1), "…");
    assert_eq!(truncate("abcdef", 0), "");
}

#[test]
fn mouse_wheel_targets_only_panel_under_pointer() {
    let mut app = App::new(synthetic_graph(), vec![], None);
    app.staging_area = Rect::new(0, 0, 20, 20);
    app.graph_area = Rect::new(20, 0, 40, 10);
    app.diff_area = Rect::new(20, 10, 40, 10);

    app.handle_mouse_scroll(5, 5, 1);
    assert_eq!(app.diff_scroll, 0);
    assert_eq!(app.scroll_y, 0);

    app.handle_mouse_scroll(30, 15, 1);
    assert_eq!(app.diff_scroll, 1);
    assert_eq!(app.scroll_y, 0);
    assert_eq!(app.focus, Focus::Graph);

    app.focus = Focus::Graph;
    app.handle_mouse_scroll(30, 5, 1);
    assert_eq!(app.diff_scroll, 1);
    assert_eq!(app.scroll_y, 3);
}

#[test]
fn fixup_waits_for_a_new_graph_selection() {
    let mut app = App::new(
        synthetic_graph(),
        vec![StatusEntry {
            original_path: None,
            path: "file".into(),
            index: 'M',
            worktree: ' ',
        }],
        None,
    );
    app.handle_key(KeyEvent::new(KeyCode::Char('f'), KeyModifiers::NONE));
    assert_eq!(app.focus, Focus::Graph);
    assert!(app.pending_fixup);
    assert!(!app.commit_dialog.visible());

    app.select_graph_index(1);
    assert_eq!(app.focus, Focus::Graph);
    assert!(app.pending_fixup);
    assert!(!app.commit_dialog.visible());
    app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert_eq!(app.focus, Focus::Commit);
    assert!(!app.pending_fixup);
    assert!(app.commit_dialog.visible());
    assert!(matches!(app.commit_dialog.mode, CommitMode::Fixup(_)));
}

#[test]
fn parses_osc11_background() {
    let cases = [
        (
            "\x1b]11;rgb:1010/2020/3030\x1b\\",
            Color::Rgb(0x10, 0x20, 0x30),
        ),
        (
            "\x1b]11;rgba:0a0a/0b0b/0c0c\x1b\\",
            Color::Rgb(0x0a, 0x0b, 0x0c),
        ),
        ("\x1b]11;#1a2b3c\x1b\\", Color::Rgb(0x1a, 0x2b, 0x3c)),
        ("\x1b]11;rgb:0a/0b/0c\x1b\\", Color::Rgb(0x0a, 0x0b, 0x0c)),
        (
            "\x1b]11;rgb:1010/2020/3030\x07",
            Color::Rgb(0x10, 0x20, 0x30),
        ),
    ];
    for (input, expected) in cases {
        assert_eq!(
            parse_osc11(input.as_bytes()),
            Some(expected),
            "for {input:?}"
        );
    }
    assert_eq!(parse_osc11(b"no response"), None);
    assert_eq!(parse_osc11(b"\x1b]10;rgb:1111/2222/3333\x1b\\"), None);
}

#[test]
fn parses_osc4_terminal_palette_responses() {
    let palette = parse_osc4(b"\x1b]4;4;rgb:8080/4040/ffff\x1b\\\x1b]4;7;rgb:dddd/dddd/dddd\x1b\\");
    assert_eq!(palette[4], Some(Color::Rgb(0x80, 0x40, 0xff)));
    assert_eq!(palette[7], Some(Color::Rgb(0xdd, 0xdd, 0xdd)));
    assert_eq!(palette[1], None);
}

fn bench_diff(line_count: usize) -> String {
    let mut diff = String::from("@@ -1,1 +1,1 @@\n");
    for index in 0..line_count {
        if index % 7 == 0 {
            diff.push_str(&format!(
                "+    let value_{index} = compute({index}, \"text\"); // comment\n"
            ));
        } else {
            diff.push_str(&format!("+    let value_{index} = compute({index});\n"));
        }
    }
    diff
}

/// Perf harness for the diff render path. Run explicitly:
/// `cargo test --release --lib bench_render_hot_path -- --ignored --nocapture`
#[test]
#[ignore = "perf measurement; run with --ignored --nocapture"]
fn bench_render_hot_path() {
    const FRAMES: usize = 30;
    for diff_lines in [500usize, 2_000, 20_000] {
        let mut app = App::new(GraphModel::default(), Vec::new(), None);
        app.diff_path = Some(GitPath::from("bench.rs"));
        app.diff_target = DiffTarget::Worktree;
        app.apply_diff_text(bench_diff(diff_lines));

        let backend = TestBackend::new(120, 40);
        let mut terminal = Terminal::new(backend).unwrap();

        terminal.draw(|f| app.draw(f)).unwrap();
        let cached_start = Instant::now();
        for _ in 0..FRAMES {
            terminal.draw(|f| app.draw(f)).unwrap();
        }
        let cached = cached_start.elapsed().as_secs_f64() * 1000.0 / FRAMES as f64;

        let miss_start = Instant::now();
        for _ in 0..FRAMES {
            app.diff_cache = None;
            terminal.draw(|f| app.draw(f)).unwrap();
        }
        let miss = miss_start.elapsed().as_secs_f64() * 1000.0 / FRAMES as f64;

        println!(
            "BENCH diff_lines={diff_lines} rendered={} cached_frame={cached:.3}ms cache_miss_frame={miss:.3}ms",
            app.diff_lines.len()
        );
    }
}

fn bench_frame(app: &mut App, frames: usize) -> f64 {
    let backend = TestBackend::new(120, 40);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| app.draw(f)).unwrap();
    let start = Instant::now();
    for _ in 0..frames {
        terminal.draw(|f| app.draw(f)).unwrap();
    }
    start.elapsed().as_secs_f64() * 1000.0 / frames as f64
}

/// Perf harness for the status pane, commit details, and the three-way
/// resolver. Run explicitly:
/// `cargo test --release --lib bench_secondary_paths -- --ignored --nocapture`
#[test]
#[ignore = "perf measurement; run with --ignored --nocapture"]
fn bench_secondary_paths() {
    const FRAMES: usize = 30;

    for n in [500usize, 2_000, 5_000] {
        let status: Vec<StatusEntry> = (0..n)
            .map(|i| StatusEntry {
                original_path: None,
                path: GitPath::from(format!("src/module/file_{i}.rs")),
                index: ' ',
                worktree: 'M',
            })
            .collect();
        let mut app = App::new(GraphModel::default(), status, None);
        for i in 0..n {
            app.diff_stats.insert(
                (GitPath::from(format!("src/module/file_{i}.rs")), false),
                (12, 3),
            );
        }
        let ms = bench_frame(&mut app, FRAMES);
        println!("BENCH status_rows={n} frame={ms:.3}ms");
    }

    for n in [2_000usize, 20_000] {
        let message = (0..n)
            .map(|i| format!("line {i} of the commit body"))
            .collect::<Vec<_>>()
            .join("\n");
        let mut commit = c("big", &[], "big message", 1);
        commit.message = message;
        let graph = GraphModel {
            commits: vec![commit],
            refs: Vec::new(),
            branch_tracking: Vec::new(),
            head_id: Some("big".into()),
            head_name: Some("main".into()),
        };
        let mut app = App::new(graph, Vec::new(), None);
        app.historical_commit = Some("big".into());
        let ms = bench_frame(&mut app, FRAMES);
        println!("BENCH details_lines={n} frame={ms:.3}ms");
    }

    for n in [2_000usize, 10_000] {
        let source = (0..n)
            .map(|i| format!("let value_{i} = compute({i}, \"text\"); // comment\n"))
            .collect::<String>();
        let mut working = source.clone();
        let middle = format!(
            "let value_{} = compute({}, \"text\"); // comment\n",
            n / 2,
            n / 2
        );
        working = working.replace(
            &middle,
            "<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> feature\n",
        );
        let versions = crate::backend::ConflictVersions {
            base: Some(source.as_bytes().to_vec()),
            ours: Some(source.as_bytes().to_vec()),
            theirs: Some(source.into_bytes()),
            working: Some(working.into_bytes()),
        };
        let view = ThreeWayView::new("conflict.rs".into(), versions);
        let mut app = App::new(GraphModel::default(), Vec::new(), None);
        app.three_way_view = Some(view);
        app.focus = Focus::Diff;
        let ms = bench_frame(&mut app, FRAMES);
        println!("BENCH three_way_lines={n} frame={ms:.3}ms");
        let text = String::from_utf8_lossy(&app.three_way_view.as_ref().unwrap().working);
        let candidate = replace_conflict_hunk(&text, 0, ConflictSide::Theirs).unwrap();
        app.three_way_view.as_mut().unwrap().preview(
            ConflictResolution::Content(candidate.into_bytes()),
            ConflictSide::Theirs,
        );
        let preview_ms = bench_frame(&mut app, FRAMES);
        let backend = TestBackend::new(120, 40);
        let mut terminal = Terminal::new(backend).unwrap();
        let cold_start = Instant::now();
        for _ in 0..FRAMES {
            app.three_way_view
                .as_ref()
                .unwrap()
                .line_cache
                .borrow_mut()
                .clear();
            terminal.draw(|frame| app.draw(frame)).unwrap();
        }
        let cold_ms = cold_start.elapsed().as_secs_f64() * 1000.0 / FRAMES as f64;
        println!(
            "BENCH three_way_lines={n} preview={preview_ms:.3}ms cold_visible_frame={cold_ms:.3}ms"
        );
    }
}

#[test]
fn wrapped_text_preserves_characters_and_spaces() {
    let text = "aaaaa bbbbb ccccc ddddd eeeee fffff ggggg";
    let chars: Vec<char> = text.chars().collect();
    let lines = wrap_text(text, 20);
    assert!(lines.len() > 1);
    assert!(lines.iter().all(|line| {
        chars[line.start..line.end]
            .iter()
            .map(|&character| char_width(character))
            .sum::<usize>()
            <= 20
    }));
    let rejoined: String = lines
        .iter()
        .map(|line| chars[line.start..line.end].iter().collect::<String>())
        .collect();
    assert_eq!(rejoined, text);
}

#[test]
fn wrapped_cursor_follows_word_wrapped_lines() {
    let text = "aaaaa bbbbb ccccc ddddd";
    let chars: Vec<char> = text.chars().collect();
    let lines = wrap_text(text, 20);
    let word_start = text.find("ddddd").expect("word");
    assert_eq!(wrapped_cursor(&lines, &chars, word_start), (1, 0));
    assert_eq!(wrapped_cursor(&lines, &chars, word_start + 2), (1, 2));
}

#[test]
fn wrapped_cursor_handles_explicit_newlines() {
    let text = "ab\ncd";
    let chars: Vec<char> = text.chars().collect();
    let lines = wrap_text(text, 10);
    assert_eq!(lines.len(), 2);
    assert_eq!(wrapped_cursor(&lines, &chars, 2), (0, 2));
    assert_eq!(wrapped_cursor(&lines, &chars, 3), (1, 0));
}

fn review_app(scenario: &str) -> (tempfile::TempDir, App) {
    let directory = tempfile::tempdir().unwrap();
    let output = std::process::Command::new("bash")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/review-regressions.sh"))
        .arg(directory.path())
        .arg(scenario)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let backend = crate::backend::open(directory.path()).unwrap();
    let app = App::new(
        backend.build_graph().unwrap(),
        backend.status().unwrap(),
        Some(backend),
    );
    (directory, app)
}

fn review_git(path: &Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .args(args)
        .current_dir(path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

#[test]
fn conflict_previews_leave_files_untouched_and_escape_cancels() {
    for (scenario, side) in [
        ("conflict", ConflictSide::Base),
        ("modify-delete", ConflictSide::Theirs),
        ("delete-modify", ConflictSide::Ours),
    ] {
        let (directory, mut app) = review_app(scenario);
        let original = std::fs::read(directory.path().join("file.txt")).unwrap();
        app.choose_selected_conflict_side(side);
        let screen = render_full_app(&mut app, 120, 40);
        assert!(screen.contains(if side == ConflictSide::Base {
            "Restore entire file from Base"
        } else {
            "Delete entire file"
        }));
        assert_eq!(
            std::fs::read(directory.path().join("file.txt")).unwrap(),
            original
        );
        assert!(!review_git(directory.path(), &["ls-files", "-u"]).is_empty());
        app.handle_key(KeyEvent::from(KeyCode::Esc));
        assert!(!app.three_way_view.as_ref().unwrap().result_preview);
        assert_eq!(
            std::fs::read(directory.path().join("file.txt")).unwrap(),
            original
        );
        app.choose_selected_conflict_side(side);
        app.confirm_selected_conflict_result();
        assert!(review_git(directory.path(), &["ls-files", "-u"]).is_empty());
        if side == ConflictSide::Base {
            assert_eq!(
                std::fs::read(directory.path().join("file.txt")).unwrap(),
                b"base\n"
            );
        } else {
            assert!(!directory.path().join("file.txt").exists());
        }
    }
}

#[test]
fn external_conflict_edits_invalidate_previews_before_writing_or_staging() {
    for refresh_first in [false, true] {
        let (directory, mut app) = review_app("conflict");
        app.choose_selected_conflict_side(ConflictSide::Theirs);
        std::fs::write(directory.path().join("file.txt"), "external resolution\n").unwrap();
        if refresh_first {
            app.reload_external_snapshot(load_repository_snapshot(directory.path()).unwrap());
            assert!(!app.three_way_view.as_ref().unwrap().result_preview);
        }
        app.confirm_selected_conflict_result();
        assert_eq!(
            std::fs::read_to_string(directory.path().join("file.txt")).unwrap(),
            "external resolution\n"
        );
        assert!(!review_git(directory.path(), &["ls-files", "-u"]).is_empty());
    }
}

#[test]
fn first_page_refresh_preserves_loaded_history_and_search_progress() {
    let (directory, mut app) = review_app("history");
    let mut snapshot = load_repository_snapshot(directory.path()).unwrap();
    assert!(snapshot.graph.commits.len() > 1);
    let before = app.graph.commits.clone();
    snapshot.graph.commits.truncate(1);
    snapshot.rows.truncate(1);
    snapshot.complete = false;
    let generation = app.graph_generation;
    app.reload_external_snapshot(snapshot);
    assert_eq!(app.graph_generation, generation);
    assert_eq!(app.graph.commits, before);
}

#[test]
fn content_refresh_updates_diff_and_preserves_then_clamps_viewport() {
    let (directory, mut app) = review_app("content");
    app.diff_area = Rect::new(0, 0, 60, 10);
    app.diff_scroll = 20;
    let selected = app.selected_status;
    let text = (0..60)
        .map(|i| format!("new content {i}\n"))
        .collect::<String>();
    std::fs::write(directory.path().join("file.txt"), text).unwrap();
    let snapshot = load_repository_snapshot(directory.path()).unwrap();
    assert_eq!(snapshot.status, app.local_status);
    let old_stats_generation = app.diff_stats_generation;
    app.reload_external_snapshot(snapshot);
    assert!(app
        .diff_lines
        .iter()
        .any(|line| line.text.contains("new content 40")));
    assert_eq!(app.diff_scroll, 20);
    assert_eq!(app.selected_status, selected);
    assert!(
        app.diff_stats_generation > old_stats_generation || app.diff_stats_pending,
        "content refresh must start or queue a counter update"
    );
    std::fs::write(directory.path().join("file.txt"), "short\n").unwrap();
    app.reload_external_snapshot(load_repository_snapshot(directory.path()).unwrap());
    assert_eq!(app.diff_scroll, 0);
}

#[test]
fn external_amend_updates_graph_details_and_diff_to_the_same_commit() {
    let (directory, mut app) = review_app("history");
    app.select_graph_index(0);
    let old = app.historical_commit.clone().unwrap();
    review_git(directory.path(), &["rm", "old-only.txt"]);
    std::fs::write(directory.path().join("file.txt"), "new-history-content\n").unwrap();
    review_git(
        directory.path(),
        &["commit", "-am", "rewritten commit", "--amend"],
    );
    let head = review_git(directory.path(), &["rev-parse", "HEAD"]);
    assert_ne!(head, old);
    app.reload_external_snapshot(load_repository_snapshot(directory.path()).unwrap());
    assert_eq!(app.selected_commit_id().as_deref(), Some(head.as_str()));
    assert_eq!(app.historical_commit.as_deref(), Some(head.as_str()));
    assert!(app.status.iter().all(|entry| entry.path != "old-only.txt"));
    assert!(app
        .diff_lines
        .iter()
        .any(|line| line.text.contains("new-history-content")));
    let screen = render_full_app(&mut app, 100, 36);
    assert!(screen.contains("rewritten commit"));
    assert!(!screen.contains("selected commit"));
}

#[test]
fn clicks_use_the_rendered_file_list_offset_and_ignore_borders_and_blank_rows() {
    for (historical, staged) in [(false, false), (false, true), (true, false)] {
        let entries = (0..30)
            .map(|i| StatusEntry {
                original_path: None,
                path: format!("file-{i:02}.txt").into(),
                index: if staged || historical { 'M' } else { ' ' },
                worktree: if staged || historical { ' ' } else { 'M' },
            })
            .collect();
        let mut app = App::new(synthetic_graph(), entries, None);
        app.focus = Focus::Status;
        app.selected_status = 20;
        app.status_section = if staged {
            StatusSection::Staged
        } else {
            StatusSection::Unstaged
        };
        if historical {
            app.historical_commit = Some("m".into());
        }
        let screen = render_full_app(&mut app, 100, 36);
        let (row, line) = screen
            .lines()
            .enumerate()
            .find(|(_, line)| line.contains("file-"))
            .unwrap();
        let column = line[..line.find("file-").unwrap()].chars().count();
        let visible = &line[line.find("file-").unwrap()..];
        let expected: usize = visible[5..7].parse().unwrap();
        assert!(expected > 0, "fixture must scroll");
        app.handle_mouse(column as u16, row as u16);
        assert_eq!(
            app.selected_status, expected,
            "historical={historical}, staged={staged}"
        );
        let before = app.selected_status;
        app.handle_mouse(app.staging_area.x, app.staging_area.y);
        assert_eq!(app.selected_status, before);
        app.status.truncate(1);
        app.refresh_status_indices();
        app.selected_status = 0;
        render_full_app(&mut app, 100, 36);
        app.handle_mouse(column as u16, row as u16 + 2);
        assert_eq!(app.selected_status, 0);
    }
}

#[test]
fn modal_wheel_input_cannot_scroll_or_refocus_background_panels() {
    use crossterm::event::MouseEvent;
    let mut app = App::new(synthetic_graph(), Vec::new(), None);
    app.select_graph_index(0);
    render_full_app(&mut app, 100, 36);
    for overlay in 0..5 {
        app.help_popup = overlay == 0;
        app.graph_action = (overlay == 1).then_some(GraphAction::Reset);
        app.commit_dialog.set_open(overlay == 2);
        app.abort_rebase_popup = overlay == 3;
        app.error_popup = (overlay == 4).then(|| "test error".into());
        for area in [app.diff_area, app.graph_area, app.details_area] {
            let mut wheel = Some((area.x + 1, area.y + 1, 1));
            app.collect_event(
                Event::Mouse(MouseEvent {
                    kind: MouseEventKind::ScrollDown,
                    column: area.x + 1,
                    row: area.y + 1,
                    modifiers: KeyModifiers::NONE,
                }),
                &mut wheel,
            );
            assert!(wheel.is_none());
            let focus = app.focus;
            // Also reject a wheel event queued before the overlay opened.
            app.handle_mouse_scroll(area.x + 1, area.y + 1, 1);
            assert_eq!(app.focus, focus);
            assert_eq!(
                (app.diff_scroll, app.scroll_y, app.details_scroll),
                (0, 0, 0)
            );
        }
    }
}

#[test]
fn escape_cancels_fixup_and_restores_normal_enter_behavior() {
    let status = vec![StatusEntry {
        original_path: None,
        path: "file.txt".into(),
        index: 'M',
        worktree: ' ',
    }];
    let mut app = App::new(synthetic_graph(), status, None);
    app.focus = Focus::Status;
    app.handle_key(KeyEvent::from(KeyCode::Char('f')));
    assert!(app.pending_fixup);
    assert!(app
        .status_line()
        .to_string()
        .contains("Choose fixup target"));
    app.handle_key(KeyEvent::from(KeyCode::Esc));
    assert!(!app.pending_fixup);
    assert_eq!(app.focus, Focus::Status);
    app.select_graph_index(1);
    app.focus = Focus::Graph;
    app.handle_key(KeyEvent::from(KeyCode::Enter));
    assert_eq!(app.graph_action, Some(GraphAction::CheckoutBranch));
    assert!(!app.commit_dialog.visible());
}

#[test]
fn another_workflow_clears_fixup_selection() {
    let mut app = App::new(synthetic_graph(), Vec::new(), None);
    app.pending_fixup = true;
    app.open_search_popup();
    assert!(!app.pending_fixup);
    app.search_popup = None;
    app.pending_fixup = true;
    app.open_graph_action(GraphAction::Reset);
    assert!(!app.pending_fixup);
}

#[cfg(unix)]
#[test]
fn whole_file_side_confirmation_restores_git_file_mode() {
    use std::os::unix::fs::PermissionsExt;
    let (directory, mut app) = review_app("modify-delete");
    let path = directory.path().join("file.txt");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    app.refresh_diff();
    app.choose_selected_conflict_side(ConflictSide::Ours);
    assert_ne!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o111,
        0
    );
    app.confirm_selected_conflict_result();
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o111,
        0
    );
    assert!(review_git(directory.path(), &["ls-files", "-u"]).is_empty());
}

#[test]
fn slow_watcher_setup_does_not_block_rendering_or_quitting() {
    let (directory, _) = review_app("content");
    let mut app = App::loading(crate::backend::open(directory.path()).unwrap());
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    app.watch_setup = Some(watch::spawn_setup(move || {
        started_tx.send(()).unwrap();
        let _ = release_rx.recv_timeout(Duration::from_secs(5));
        Err("deliberately delayed watcher".into())
    }));
    started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(matches!(
        app.watch_setup.as_ref().unwrap().try_recv(),
        Err(TryRecvError::Empty)
    ));
    app.poll_repository_watcher();
    let frame = render_full_app(&mut app, 120, 40);
    assert!(
        frame.contains("Loading"),
        "loading UI should render while watcher is blocked"
    );
    assert!(app.handle_key(KeyEvent::from(KeyCode::Char('q'))));
    // Closing the receiver does not wait for the setup thread or lose ownership
    // of an eventual watcher: the worker drops it if sending its result fails.
    app.watch_setup = None;
    release_tx.send(()).unwrap();
}

#[test]
fn watcher_failure_falls_back_to_polling_external_changes() {
    let (directory, mut app) = review_app("content");
    let (sender, receiver) = mpsc::channel();
    app.watch_setup = Some(receiver);
    sender
        .send(Err("OS file watch limit reached".into()))
        .unwrap();
    app.poll_repository_watcher();
    assert!(app.watch_setup.is_none());
    assert!(app.repository_watcher.is_none());
    assert!(app.status_line().to_string().contains("polling every 5s"));

    // The fallback immediately catches changes missed during registration.
    std::fs::write(directory.path().join("fallback.txt"), "first\n").unwrap();
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        app.poll_repository_refresh();
        if app
            .local_status
            .iter()
            .any(|entry| entry.path == "fallback.txt")
        {
            break;
        }
        assert!(
            Instant::now() < until,
            "fallback did not load external file"
        );
        thread::sleep(Duration::from_millis(5));
    }
    assert!(app.status_line().to_string().contains("polling every 5s"));
    assert!(!app.refresh.in_progress);

    // Subsequent changes are detected without any filesystem events, but
    // not before the next interval. Staging is an index-only change.
    review_git(directory.path(), &["add", "fallback.txt"]);
    app.poll_repository_refresh();
    assert!(!app.refresh.in_progress);
    assert!(!app
        .local_status
        .iter()
        .any(|entry| entry.path == "fallback.txt" && entry.index == 'A'));
    app.watcher_poll_deadline = Some(Instant::now());
    app.poll_repository_refresh();
    assert!(app.refresh.in_progress);
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        app.poll_repository_refresh();
        if app
            .local_status
            .iter()
            .any(|entry| entry.path == "fallback.txt" && entry.index == 'A')
        {
            break;
        }
        assert!(
            Instant::now() < until,
            "fallback did not load external staging"
        );
        thread::sleep(Duration::from_millis(5));
    }
    assert!(app.watcher_poll_deadline.unwrap() > Instant::now());
    app.watch_error = Some("snapshot failed".into());
    assert!(app.status_line().to_string().contains("snapshot failed"));
    app.watch_error = None;
    app.action_error = Some("action failed".into());
    assert!(app.status_line().to_string().contains("action failed"));
}

#[test]
fn watcher_polling_defers_during_editing_and_does_not_overlap_refreshes() {
    let (_directory, mut app) = review_app("content");
    app.watcher_poll_deadline = Some(Instant::now());
    app.commit_dialog.set_open(true);
    app.poll_repository_refresh();
    assert!(!app.refresh.in_progress);
    assert!(app.refresh.deadline.is_some());
    app.commit_dialog.set_open(false);
    app.refresh.in_progress = true;
    app.poll_repository_refresh();
    assert!(
        app.refresh.deadline.is_some(),
        "pending refresh must wait for the running worker"
    );
    app.refresh.in_progress = false;
    app.poll_repository_refresh();
    assert!(app.refresh.in_progress);
    assert!(app.refresh.deadline.is_none());
}

#[test]
fn watcher_completion_catches_changes_made_during_registration() {
    let (directory, mut app) = review_app("content");
    let path = directory.path().to_path_buf();
    let events = app.watch_tx.clone();
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    app.watch_setup = Some(watch::spawn_setup(move || {
        started_tx.send(()).unwrap();
        release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        watch::create_watcher(&path, events)
    }));
    started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    app.reload_external_snapshot(load_repository_snapshot(directory.path()).unwrap());
    std::fs::write(directory.path().join("during-setup.txt"), "new file\n").unwrap();
    assert!(!app
        .local_status
        .iter()
        .any(|entry| entry.path == "during-setup.txt"));
    release_tx.send(()).unwrap();
    let until = Instant::now() + Duration::from_secs(5);
    while app.repository_watcher.is_none() && Instant::now() < until {
        app.poll_repository_watcher();
        thread::sleep(Duration::from_millis(5));
    }
    assert!(
        app.repository_watcher.is_some(),
        "watcher setup failed: {:?}",
        app.watcher_error
    );
    if cfg!(target_os = "macos") {
        assert!(app.watcher_poll_deadline.is_some());
    } else {
        assert!(app.watcher_poll_deadline.is_none());
    }
    // A pending filesystem event must not postpone the immediate catch-up.
    let _ = app.watch_tx.try_send(());
    app.poll_repository_refresh();
    assert!(app.refresh.in_progress);
    while !app
        .local_status
        .iter()
        .any(|entry| entry.path == "during-setup.txt")
        && Instant::now() < until
    {
        app.poll_repository_refresh();
        thread::sleep(Duration::from_millis(5));
    }
    assert!(app
        .local_status
        .iter()
        .any(|entry| entry.path == "during-setup.txt"));
}

#[test]
fn native_watcher_signals_atomic_git_index_and_worktree_changes() {
    let (directory, app) = review_app("content");
    let (sender, receiver) = mpsc::sync_channel(8);
    let _watcher = watch::create_watcher(directory.path(), sender).unwrap();
    std::fs::write(directory.path().join("external.txt"), "external\n").unwrap();
    let worktree_event = receiver.recv_timeout(Duration::from_secs(8));
    assert!(worktree_event.is_ok(), "worktree update was not observed");
    review_git(directory.path(), &["add", "file.txt"]);
    let index_event = receiver.recv_timeout(Duration::from_secs(8));
    assert!(index_event.is_ok(), "Git index update was not observed");
    drop(app);
}

#[test]
fn watcher_roots_retain_external_git_metadata() {
    let paths = [
        "/repo/.git/refs",
        "/common/.git/worktrees/tree",
        "/repo",
        "/repo/.git",
        "/common/.git",
        "/repo-other",
        "/repo",
    ];
    let roots = watch::watch_roots(paths.into_iter().map(PathBuf::from).collect());
    let expected = if cfg!(target_os = "macos") {
        vec![
            PathBuf::from("/repo"),
            PathBuf::from("/repo-other"),
            PathBuf::from("/common/.git"),
        ]
    } else {
        vec![
            PathBuf::from("/repo"),
            PathBuf::from("/repo-other"),
            PathBuf::from("/common/.git"),
            PathBuf::from("/repo/.git"),
        ]
    };
    assert_eq!(roots, expected);
}

#[test]
fn ordinary_diffs_pan_by_cells_and_keep_side_columns_aligned() {
    assert_eq!(skip_columns("👩‍💻x", 1), " x");
    assert_eq!(skip_columns("👩‍💻x", 2), "x");
    assert_eq!(skip_columns("a界b", 1), "界b");
    assert_eq!(skip_columns("a界b", 2), " b");
    assert_eq!(skip_columns("a界b", 3), "b");
    assert_eq!(skip_columns("e\u{301}界b", 1), "界b");
    let lines = parse_diff("@@ -1 +1 @@\n-界界old\n+界界new\n");
    let side = render_diff(&lines, DiffMode::SideBySide, 23, "file.txt", 1, 1, false);
    assert_eq!(side[1].width(), 23);
    let unified = render_diff(&lines, DiffMode::Unified, 40, "file.txt", 1, 1, false);
    assert!(unified[1].to_string().contains("- 界old"));
}

#[test]
fn idle_redraws_sleep_until_input_completion_or_animation() {
    let mut app = App::new(synthetic_graph(), Vec::new(), None);
    app.redraw = false;
    app.poll_update();
    app.poll_remote_operation();
    assert_eq!(app.redraw_interval(), None);
    app.handle_event(Event::Resize(80, 24));
    // The event collector marks input, including resize, as needing a frame.
    let mut wheel = None;
    app.collect_event(Event::Resize(100, 30), &mut wheel);
    assert_eq!(app.redraw_interval(), Some(Duration::from_millis(16)));
    app.redraw = false;
    app.loading = true;
    assert_eq!(app.redraw_interval(), Some(Duration::from_millis(100)));
    app.loading = false;
    app.update_tx.send(UpdateEvent::Install(Ok(true))).unwrap();
    app.poll_update();
    assert_eq!(app.redraw_interval(), Some(Duration::from_millis(16)));
    assert_eq!(app.update_status, UpdateStatus::RestartRequired);
    app.redraw = false;
    app.remote_notice = Some(("Done".into(), Instant::now() - Duration::from_secs(4)));
    app.poll_remote_operation();
    assert!(
        app.redraw,
        "expiring a notice must repaint without user input"
    );
}

#[cfg(test)]
fn three_way_rows(versions: &crate::backend::ConflictVersions) -> Vec<ThreeWayRow> {
    conflict::ConflictSources::new(versions).rows_for_result(&String::from_utf8_lossy(
        versions.working.as_deref().unwrap_or_default(),
    ))
}

#[test]
fn renamed_file_list_displays_both_paths_on_the_correct_side() {
    let mut app = App::new(
        synthetic_graph(),
        vec![StatusEntry {
            path: GitPath::from("new.txt"),
            original_path: Some(GitPath::from("old.txt")),
            index: 'R',
            worktree: 'M',
        }],
        None,
    );
    assert!(app
        .file_status_line(0, true, 80)
        .to_string()
        .contains("old.txt → new.txt"));
    assert!(!app
        .file_status_line(0, false, 80)
        .to_string()
        .contains("old.txt"));
    app.historical_commit = Some("commit".into());
    assert!(app
        .file_status_line(0, false, 80)
        .to_string()
        .contains("old.txt → new.txt"));
}

#[test]
fn rename_only_diff_is_metadata_without_fake_line_numbers_or_hunks() {
    let lines = parse_diff(
        "diff --git a/old b/new\nsimilarity index 100%\nrename from old\nrename to new\n",
    );
    assert_eq!(lines.len(), 3);
    assert!(lines
        .iter()
        .all(|line| line.kind == DiffKind::Meta && line.old_no.is_none() && line.new_no.is_none()));
    assert!(diff_hunk_headers(&lines).is_empty());
}

#[test]
fn combined_conflict_choices_preserve_order_and_leave_other_hunks_untouched() {
    let text = "before\n<<<<<<< ours\nleft\n||||||| base\nbase\n=======\nright\n>>>>>>> theirs\nbetween\n<<<<<<< ours\nsecond left\n=======\nsecond right\n>>>>>>> theirs\nafter\n";
    for (choice, expected) in [
        (ConflictSide::OursThenTheirs, "left\nright\n"),
        (ConflictSide::TheirsThenOurs, "right\nleft\n"),
    ] {
        let result = replace_conflict_hunk(text, 0, choice).unwrap();
        assert!(result.starts_with(&format!("before\n{expected}between\n")));
        assert_eq!(conflict_hunks(&result).len(), 1);
        assert!(result.ends_with("second right\n>>>>>>> theirs\nafter\n"));
    }
}

#[test]
fn numbered_conflict_choices_preview_apply_and_undo_the_staged_result() {
    for (key, expected) in [('3', "ours\ntheirs\n"), ('4', "theirs\nours\n")] {
        let (repo, mut app) = review_app("conflict");
        app.focus = Focus::Diff;
        let original = std::fs::read(repo.path().join("file.txt")).unwrap();
        app.handle_key(KeyEvent::from(KeyCode::Char(key)));
        assert!(app.three_way_view.as_ref().unwrap().result_preview);
        assert_eq!(
            std::fs::read(repo.path().join("file.txt")).unwrap(),
            original
        );
        app.handle_key(KeyEvent::from(KeyCode::Enter));
        assert_eq!(
            std::fs::read_to_string(repo.path().join("file.txt")).unwrap(),
            expected
        );
        assert!(review_git(repo.path(), &["ls-files", "-u"]).is_empty());
        app.handle_key(KeyEvent::from(KeyCode::Char('u')));
        let limit = Instant::now() + Duration::from_secs(5);
        while app.local_job.is_some() && Instant::now() < limit {
            app.poll_local_job();
            thread::sleep(Duration::from_millis(10));
        }
        assert!(app.local_job.is_none());
        assert!(app.error_popup.is_none(), "{:?}", app.error_popup);
        assert_eq!(
            std::fs::read(repo.path().join("file.txt")).unwrap(),
            original
        );
        assert!(!review_git(repo.path(), &["ls-files", "-u"]).is_empty());
        assert!(app.three_way_view.is_some());
    }
}

#[test]
fn base_view_is_read_only_and_separate_from_restore_base() {
    let (repo, mut app) = review_app("conflict");
    app.focus = Focus::Diff;
    let before = std::fs::read(repo.path().join("file.txt")).unwrap();
    app.handle_key(KeyEvent::from(KeyCode::Char('b')));
    assert!(app.three_way_view.as_ref().unwrap().show_base);
    assert!(!app.three_way_view.as_ref().unwrap().result_preview);
    assert!(render_full_app(&mut app, 120, 40).contains("Base"));
    assert_eq!(std::fs::read(repo.path().join("file.txt")).unwrap(), before);
    app.handle_key(KeyEvent::from(KeyCode::Char('b')));
    assert!(!app.three_way_view.as_ref().unwrap().show_base);
    app.handle_key(KeyEvent::from(KeyCode::Char('B')));
    assert_eq!(
        app.three_way_view.as_ref().unwrap().chosen_side,
        Some(ConflictSide::Base)
    );
    assert_eq!(std::fs::read(repo.path().join("file.txt")).unwrap(), before);
}

#[test]
fn auto_fetch_completions_preserve_focus_and_keep_errors_out_of_modals() {
    for failure in [false, true] {
        let mut app = App::new(synthetic_graph(), vec![], None);
        app.focus = Focus::Diff;
        app.selected_graph = 2;
        app.scroll_y = 1;
        let (tx, rx) = mpsc::channel();
        app.auto_fetch.worker = Some(rx);
        tx.send(auto_fetch::AutoFetchCompletion {
            interval: Some(Duration::from_secs(120)),
            result: if failure {
                Err("offline".into())
            } else {
                Ok(1)
            },
        })
        .unwrap();
        app.poll_auto_fetch();
        assert_eq!(app.focus, Focus::Diff);
        assert_eq!(app.selected_graph, 2);
        assert_eq!(app.scroll_y, 1);
        assert!(app.error_popup.is_none());
        assert!(app.refresh.preserve_scroll);
        assert!(app.auto_fetch.deadline.is_some());
        assert_eq!(app.auto_fetch.last_error.is_some(), failure);
        assert_eq!(app.auto_fetch.last_success.is_some(), !failure);
    }
}

#[test]
fn auto_fetch_defers_during_editing_or_rebase() {
    let mut app = App::new(synthetic_graph(), vec![], None);
    app.repository_path = Some(std::env::temp_dir().join("unused-auto-fetch-test"));
    app.auto_fetch.deadline = Some(Instant::now());
    app.commit_dialog.set_open(true);
    app.poll_auto_fetch();
    assert!(app.auto_fetch.worker.is_none());
    app.commit_dialog.set_open(false);
    app.rebase_active = true;
    app.poll_auto_fetch();
    assert!(app.auto_fetch.worker.is_none());
}

#[test]
fn graph_fixup_shortcut_requires_an_eligible_target_and_staged_changes() {
    let mut app = shortcut_test_app();
    app.focus = Focus::Graph;
    app.selected_graph = 2;
    assert!(!app.panel_actions().iter().any(|(key, _)| *key == "f"));
    app.local_status.retain(|entry| entry.index == 'M');
    let entries = app.panel_commands();
    let command = entries
        .iter()
        .find(|command| command.id == CommandId::FixupAutosquash)
        .unwrap();
    assert_eq!(command.key, "f");
    assert!(entries
        .iter()
        .any(|command| command.id == CommandId::Autosquash && command.key.is_empty()));
    app.focus = Focus::Status;
    assert!(!app
        .panel_commands()
        .iter()
        .any(|command| command.id == CommandId::FixupAutosquash));
}

#[test]
fn pull_dialog_lists_one_time_strategies_and_cancels_without_running_git() {
    let mut app = shortcut_test_app();
    app.focus = Focus::Graph;
    app.selected_graph = 1;
    app.open_graph_action(GraphAction::Pull);
    assert_eq!(app.pull_focus, 0);
    let rendered = render_full_app(&mut app, 120, 40);
    for label in [
        "Configured",
        "Fast-forward only",
        "Rebase",
        "Merge",
        "Git settings are unchanged",
    ] {
        assert!(rendered.contains(label), "{rendered}");
    }
    app.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    assert_eq!(app.pull_focus, 1);
    app.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
    assert_eq!(app.pull_focus, 2);
    app.handle_key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
    assert_eq!(app.pull_focus, 1);
    app.handle_key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
    app.handle_key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
    assert_eq!(app.pull_focus, 4);
    app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(app.graph_action.is_none());
    assert!(!app.git_busy());
    assert_eq!(app.focus, Focus::Graph);
}

#[test]
fn branch_reset_warning_fits_a_standard_terminal() {
    let mut app = shortcut_test_app();
    app.branch_update = Some(BranchUpdate {
        branch: "main".into(),
        old_tip: "123".into(),
        upstream: "origin/main".into(),
        remote: "origin".into(),
        source: "refs/heads/main".into(),
        head_ref: Some("refs/heads/main".into()),
    });
    app.graph_action = Some(GraphAction::ResetBranchRemote);
    app.commit_field = CommitField::Cancel;
    app.focus = Focus::Commit;
    let rendered = render_full_app(&mut app, 80, 24);
    assert!(
        rendered.contains("Staged and unstaged changes will be discarded"),
        "{rendered}"
    );
    assert!(rendered.contains("may also be removed"), "{rendered}");
    assert!(rendered.contains("Cancel"), "{rendered}");
}

#[test]
fn wheel_navigates_both_file_sections_and_changes_without_crossing_boundaries() {
    for historical in [false, true] {
        let entries = (0..80)
            .map(|i| StatusEntry {
                original_path: None,
                path: format!("wheel-{i:03}.txt").into(),
                index: if historical || i >= 40 { 'M' } else { ' ' },
                worktree: if !historical && i < 40 { 'M' } else { ' ' },
            })
            .collect();
        let mut app = App::new(synthetic_graph(), entries, None);
        if historical {
            app.historical_commit = Some("m".into());
        }
        render_full_app(&mut app, 120, 40);
        let pane = if historical {
            app.staging_area
        } else {
            app.staging_panes(app.staging_area)[0]
        };
        app.focus = Focus::Graph;
        app.handle_mouse_scroll(pane.x + 2, pane.y + 2, 4);
        assert_eq!(app.selected_status, 12);
        assert_eq!(app.focus, Focus::Status);
        app.handle_mouse_scroll(pane.x + 2, pane.y + 2, -2);
        assert_eq!(app.selected_status, 6);
        app.handle_mouse_scroll(pane.x + 2, pane.y + 2, 100);
        assert_eq!(app.selected_status, if historical { 79 } else { 39 });
        if !historical {
            let pane = app.staging_panes(app.staging_area)[1];
            app.handle_mouse_scroll(pane.x + 2, pane.y + 2, 2);
            assert_eq!(app.status_section, StatusSection::Staged);
            assert_eq!(app.selected_status, 46);
            app.handle_mouse_scroll(pane.x + 2, pane.y + 2, -100);
            assert_eq!(app.selected_status, 40);
        }
    }
}

#[test]
fn wheel_scrolls_hovered_graph_without_keyboard_focus_and_preserves_delta() {
    let mut app = App::new(synthetic_graph(), vec![], None);
    app.graph_area = Rect::new(0, 0, 40, 10);
    app.diff_area = Rect::new(40, 0, 40, 10);
    app.details_area = Rect::new(0, 10, 40, 10);
    app.focus = Focus::Status;
    app.handle_mouse_scroll(2, 2, 3);
    assert_eq!(app.scroll_y, 9);
    assert_eq!(app.focus, Focus::Status);
    app.handle_mouse_scroll(42, 2, 5);
    assert_eq!(app.diff_scroll, 5);
    app.historical_commit = Some("m".into());
    app.handle_mouse_scroll(2, 12, 4);
    assert_eq!(app.details_scroll, 4);
    assert_eq!(app.focus, Focus::Details);
}

#[test]
fn diff_worker_keeps_only_latest_pending_selection_and_ignores_stale_results() {
    let entries = (0..300)
        .map(|i| StatusEntry {
            original_path: None,
            path: format!("file-{i:03}.txt").into(),
            index: ' ',
            worktree: 'M',
        })
        .collect();
    let mut app = App::new(synthetic_graph(), entries, None);
    app.repository_path = Some(PathBuf::from("/unused-test-repository"));
    let (started, start_rx) = mpsc::channel();
    let (release, release_rx) = mpsc::channel();
    let (loaded, loaded_rx) = mpsc::channel();
    app.diff_loader = Some(diff_loader::DiffLoader::with_reader(move |request| {
        started.send(request.entry.path.clone()).unwrap();
        release_rx.recv().unwrap();
        loaded.send(request.entry.path.clone()).unwrap();
        let diff = format!("@@ -1 +1 @@\n-old\n+{}\n", request.entry.path.display());
        Ok((
            DiffPresentation {
                display: diff.clone(),
                patch: diff,
            },
            1,
        ))
    }));
    app.selected_status = 0;
    app.refresh_diff();
    assert_eq!(
        start_rx.recv_timeout(Duration::from_secs(2)).unwrap(),
        GitPath::from("file-000.txt")
    );
    app.execute_panel_command(CommandId::HunkMode);
    assert!(
        app.hunk_mode,
        "mode changes should survive a slow diff read"
    );
    assert!(!app
        .panel_commands()
        .iter()
        .any(|command| command.id == CommandId::ApplySelection));
    // Navigation remains available even though the worker is deliberately blocked.
    for _ in 0..299 {
        app.move_status_selection(1, false);
    }
    assert_eq!(app.selected_status, 299);
    assert!(app.diff_loading);
    assert!(app.diff_lines.is_empty());
    release.send(()).unwrap();
    assert_eq!(
        loaded_rx.recv_timeout(Duration::from_secs(2)).unwrap(),
        GitPath::from("file-000.txt")
    );
    assert_eq!(
        start_rx.recv_timeout(Duration::from_secs(2)).unwrap(),
        GitPath::from("file-299.txt")
    );
    // Arrival of the second request guarantees the first result was published.
    app.poll_diff_load();
    assert!(app.diff_loading);
    assert!(
        app.diff_lines.is_empty(),
        "stale results must not appear under the new filename"
    );
    release.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while app.diff_loading && Instant::now() < deadline {
        app.poll_diff_load();
        thread::sleep(Duration::from_millis(1));
    }
    assert!(!app.diff_loading);
    assert!(app
        .diff_lines
        .iter()
        .any(|line| line.text.contains("file-299.txt")));
    assert!(
        start_rx.try_recv().is_err(),
        "intermediate selections must not spawn reads"
    );
    app.diff_area = Rect::new(0, 0, 120, 10);
    app.diff_scroll = 100;
    app.diff_scroll_x = 100;
    app.refresh_diff();
    assert!(app.diff_loading);
    assert!(
        app.diff_lines
            .iter()
            .any(|line| line.text.contains("file-299.txt")),
        "refreshing the same file must not blank its diff"
    );
    assert!(
        !app.panel_commands()
            .iter()
            .any(|command| command.id == CommandId::ApplySelection),
        "partial changes must wait for the refreshed diff"
    );
    start_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    release.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while app.diff_loading && Instant::now() < deadline {
        app.poll_diff_load();
        thread::sleep(Duration::from_millis(1));
    }
    assert!(!app.diff_loading);
    assert_eq!((app.diff_scroll, app.diff_scroll_x), (0, 0));
}

#[test]
fn staging_counters_stay_visible_and_refresh_requests_are_coalesced() {
    let mut app = App::new(
        synthetic_graph(),
        vec![StatusEntry {
            original_path: None,
            path: "file.txt".into(),
            index: 'M',
            worktree: 'M',
        }],
        None,
    );
    let path = GitPath::from("file.txt");
    app.diff_stats.insert((path.clone(), false), (2, 1));
    app.diff_hunk_counts.insert(path.clone(), (1, 2));
    app.repository_path = Some(PathBuf::from("/unused-test-repository"));
    app.diff_stats_in_progress = true;
    app.diff_stats_generation = 42;
    for _ in 0..20 {
        app.refresh_diff_stats();
    }
    assert_eq!(app.diff_stats.get(&(path.clone(), false)), Some(&(2, 1)));
    assert_eq!(app.diff_hunk_counts.get(&path), Some(&(1, 2)));
    assert!(app.diff_stats_pending);
    assert_eq!(
        app.diff_stats_generation, 42,
        "refreshes must not launch overlapping workers"
    );
    app.repository_path = None;
    app.diff_stats_tx
        .send(DiffStatsCompletion {
            generation: 42,
            context: None,
            result: Ok(refresh::DiffStatsSnapshot {
                stats: vec![PathDiffStats {
                    path: path.clone(),
                    staged: false,
                    added: 4,
                    removed: 3,
                }],
                hunks: vec![(path.clone(), (1, 3))],
            }),
        })
        .unwrap();
    app.poll_diff_stats();
    assert_eq!(app.diff_stats.get(&(path.clone(), false)), Some(&(4, 3)));
    assert_eq!(app.diff_hunk_counts.get(&path), Some(&(1, 3)));
    assert!(!app.diff_stats_in_progress);
    assert!(!app.diff_stats_pending);
    app.status.clear();
    app.refresh_diff_stats();
    assert!(app.diff_stats.is_empty());
    assert!(app.diff_hunk_counts.is_empty());
}

#[test]
fn counters_from_an_old_commit_context_cannot_replace_worktree_counters() {
    let mut app = App::new(
        synthetic_graph(),
        vec![StatusEntry {
            original_path: None,
            path: "file.txt".into(),
            index: ' ',
            worktree: 'M',
        }],
        None,
    );
    let path = GitPath::from("file.txt");
    app.diff_stats.insert((path.clone(), false), (2, 1));
    app.diff_stats_tx
        .send(DiffStatsCompletion {
            generation: app.diff_stats_generation,
            context: Some("old-commit".into()),
            result: Ok(refresh::DiffStatsSnapshot {
                stats: vec![PathDiffStats {
                    path: path.clone(),
                    staged: false,
                    added: 99,
                    removed: 99,
                }],
                hunks: vec![],
            }),
        })
        .unwrap();
    app.poll_diff_stats();
    assert_eq!(app.diff_stats.get(&(path.clone(), false)), Some(&(2, 1)));
    app.historical_commit = Some("new-commit".into());
    app.refresh_diff_stats();
    assert!(
        app.diff_stats.is_empty(),
        "different commit contexts must not reuse counters"
    );
}

#[test]
fn checkout_picker_includes_all_branches_and_preserves_choice_on_cancel() {
    let mut graph = synthetic_graph();
    graph.refs.extend([
        RefLabel {
            kind: RefKind::LocalBranch,
            name: "feature/new".into(),
            id: "m".into(),
        },
        RefLabel {
            kind: RefKind::RemoteBranch,
            name: "origin/main".into(),
            id: "m".into(),
        },
        RefLabel {
            kind: RefKind::RemoteBranch,
            name: "origin/other".into(),
            id: "m".into(),
        },
    ]);
    let mut app = App::new(graph, Vec::new(), None);
    app.focus = Focus::Graph;
    app.handle_key(KeyEvent::from(KeyCode::Enter));
    assert_eq!(app.graph_action, Some(GraphAction::CheckoutBranch));
    assert_eq!(
        app.checkout_targets
            .iter()
            .map(|target| target.name.as_str())
            .collect::<Vec<_>>(),
        vec!["feature/new", "main", "origin/other"]
    );
    assert_eq!(app.checkout_selection, 0);
    app.handle_key(KeyEvent::from(KeyCode::Up));
    assert_eq!(app.checkout_selection, 2);
    let screen = render_full_app(&mut app, 100, 24);
    assert!(screen.contains("origin/other (remote)"));
    assert!(screen.contains("main (current)"));
    app.handle_key(KeyEvent::from(KeyCode::Tab));
    assert_eq!(app.checkout_selection, 0);
    app.handle_key(KeyEvent::from(KeyCode::Esc));
    assert_eq!(app.graph_action, None);
    assert_eq!(app.graph.head_name.as_deref(), Some("main"));
    assert_eq!(app.focus, Focus::Graph);
}

#[test]
fn branch_dialog_defaults_to_checkout_and_exposes_a_toggle() {
    let mut app = App::new(synthetic_graph(), Vec::new(), None);
    app.open_graph_action(GraphAction::Branch);
    assert!(app.checkout_after_create);
    let screen = render_full_app(&mut app, 100, 24);
    assert!(screen.contains("[x] Checkout after creating"));
    app.handle_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
    assert!(!app.checkout_after_create);
    assert!(app.graph_action_input.is_empty());
    app.handle_key(KeyEvent::from(KeyCode::Esc));
    app.open_graph_action(GraphAction::Branch);
    assert!(app.checkout_after_create);
}

#[test]
fn checkout_picker_offers_the_worktree_of_the_chosen_branch() {
    let (directory, mut app) = review_app("history");
    let other = tempfile::tempdir().unwrap();
    let checkout_path = other.path().join("checkout");
    review_git(
        directory.path(),
        &[
            "worktree",
            "add",
            "-b",
            "feature/occupied",
            checkout_path.to_str().unwrap(),
        ],
    );
    let original_branch = review_git(directory.path(), &["branch", "--show-current"]);
    app.graph = app.backend.as_ref().unwrap().build_graph().unwrap();
    app.rebuild_graph_indexes();
    app.select_head_commit();
    app.focus = Focus::Graph;
    app.open_branch_ref_action(GraphAction::CheckoutBranch);
    app.checkout_selection = app
        .checkout_targets
        .iter()
        .position(|target| target.name == "feature/occupied")
        .unwrap();
    app.run_graph_action();
    match app
        .worktrees
        .as_ref()
        .expect("occupied branch opens the worktree picker")
    {
        worktrees::Dialog::List { trees, selected } => {
            assert_eq!(trees[*selected].branch.as_deref(), Some("feature/occupied"));
        }
        _ => panic!("expected a worktree list"),
    }
    assert!(app.graph_action.is_none());
    assert_eq!(
        review_git(directory.path(), &["branch", "--show-current"]),
        original_branch
    );
}
