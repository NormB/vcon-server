// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The trace recorder (`trace.rs`): what it records, how it names
//! tenants, how it renders events, and how a traced test writes or
//! compares its trace.

use super::trace::{self, Event};
use crate::audit::server::Standing;
use crate::ids::TenantId;

fn id(n: u8) -> TenantId {
    TenantId([n; 16])
}

/// Records `body` on this thread and answers the rendered lines.
fn lines_of(body: impl FnOnce()) -> Vec<String> {
    trace::start();
    body();
    trace::finish()
}

fn start_line() -> String {
    r#"{"e": "start", "refused": [], "unchecked": []}"#.to_string()
}

// Success.

#[test]
fn a_recording_starts_with_the_start_it_was_made_in() {
    assert_eq!(lines_of(|| {}), vec![start_line()], "only the first start");
}

#[test]
fn an_append_is_named_by_its_tenant() {
    let lines = lines_of(|| {
        trace::tenant(id(1), "acme");
        trace::emit(Event::Append(id(1)));
    });
    assert_eq!(lines[1], r#"{"e": "append", "t": "t1"}"#, "the append line");
}

#[test]
fn an_admin_record_is_a_line_with_no_tenant() {
    let lines = lines_of(|| trace::emit(Event::Admin));
    assert_eq!(lines[1], r#"{"e": "admin"}"#, "the admin line");
}

#[test]
fn a_tenant_checkpoint_is_named_by_its_tenant() {
    let lines = lines_of(|| {
        trace::tenant(id(1), "acme");
        trace::emit(Event::Cp(id(1)));
    });
    assert_eq!(lines[1], r#"{"e": "cp", "t": "t1"}"#, "the cp line");
}

#[test]
fn an_admin_checkpoint_is_a_line_with_no_tenant() {
    let lines = lines_of(|| trace::emit(Event::AdminCp));
    assert_eq!(lines[1], r#"{"e": "admin_cp"}"#, "the admin_cp line");
}

#[test]
fn a_server_checkpoint_carries_its_n() {
    let lines = lines_of(|| trace::emit(Event::ServerCp(7)));
    assert_eq!(
        lines[1], r#"{"e": "server_cp", "n": 7}"#,
        "the server_cp line"
    );
}

#[test]
fn an_anchor_line_is_a_line_with_no_fields() {
    let lines = lines_of(|| trace::emit(Event::Anchor));
    assert_eq!(lines[1], r#"{"e": "anchor"}"#, "the anchor line");
}

#[test]
fn a_stop_is_a_line_with_no_fields() {
    let lines = lines_of(|| trace::emit(Event::Stop));
    assert_eq!(lines[1], r#"{"e": "stop"}"#, "the stop line");
}

#[test]
fn a_start_names_its_refused_and_unchecked_tenants() {
    let lines = lines_of(|| {
        trace::tenant(id(1), "acme");
        trace::tenant(id(2), "beta");
        trace::emit(Event::Start {
            refused: vec![id(2)],
            unchecked: vec![id(1)],
        });
    });
    assert_eq!(
        lines[1], r#"{"e": "start", "refused": ["t2"], "unchecked": ["t1"]}"#,
        "the start line"
    );
}

#[test]
fn a_refused_start_names_how_the_anchor_stands() {
    let lines = lines_of(|| {
        trace::emit(Event::StartRefused(Standing::Behind));
        trace::emit(Event::StartRefused(Standing::Differs));
    });
    assert_eq!(
        lines[1..],
        [
            r#"{"e": "start_refused", "result": "behind"}"#,
            r#"{"e": "start_refused", "result": "differs"}"#
        ],
        "the start_refused lines"
    );
}

#[test]
fn a_restored_tenant_carries_the_counts_of_its_copy() {
    let lines = lines_of(|| {
        trace::tenant(id(1), "acme");
        trace::emit(Event::Append(id(1)));
        trace::emit(Event::Cp(id(1)));
        trace::copied(id(1));
        trace::emit(Event::Append(id(1)));
        trace::emit(Event::Cp(id(1)));
        trace::emit(Event::Stop);
        trace::emit(Event::RestoreTenant(id(1)));
    });
    assert_eq!(
        lines.last().expect("a line"),
        r#"{"e": "restore_tenant", "t": "t1", "log": 1, "cps": 1}"#,
        "the copy held one append and one checkpoint"
    );
}

#[test]
fn a_restored_server_carries_its_server_checkpoints() {
    let lines = lines_of(|| trace::emit(Event::RestoreServer { scps: 1 }));
    assert_eq!(
        lines[1], r#"{"e": "restore_server", "scps": 1}"#,
        "the restore_server line"
    );
}

#[test]
fn tenants_are_named_in_the_order_of_their_names() {
    let lines = lines_of(|| {
        trace::tenant(id(9), "beta");
        trace::tenant(id(1), "acme");
        trace::emit(Event::Append(id(9)));
        trace::emit(Event::Append(id(1)));
    });
    assert_eq!(
        lines[1..],
        [
            r#"{"e": "append", "t": "t2"}"#,
            r#"{"e": "append", "t": "t1"}"#
        ],
        "acme is t1 though registered second: ids() lists tenants by name"
    );
}

#[test]
fn the_tenants_are_listed_by_name() {
    trace::start();
    trace::tenant(id(2), "beta");
    trace::tenant(id(1), "acme");
    assert_eq!(
        trace::names(),
        vec!["t1".to_string(), "t2".to_string()],
        "every registered tenant, named"
    );
    trace::finish();
}

#[test]
fn events_keep_the_order_they_were_made_in() {
    let lines = lines_of(|| {
        trace::emit(Event::Admin);
        trace::emit(Event::AdminCp);
        trace::emit(Event::ServerCp(1));
        trace::emit(Event::Anchor);
    });
    assert_eq!(
        lines[1..],
        [
            r#"{"e": "admin"}"#,
            r#"{"e": "admin_cp"}"#,
            r#"{"e": "server_cp", "n": 1}"#,
            r#"{"e": "anchor"}"#
        ],
        "in order"
    );
}

#[test]
fn a_trace_is_written_when_asked() {
    let dir = tempfile::tempdir().expect("dir");
    let lines = vec![start_line()];
    trace::settle(dir.path(), "a_test", &lines, true).expect("written");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a_test.jsonl")).expect("read"),
        format!("{}\n", start_line()),
        "one line, ended by a newline"
    );
}

#[test]
fn a_trace_equal_to_its_file_passes() {
    let dir = tempfile::tempdir().expect("dir");
    let lines = vec![start_line(), r#"{"e": "admin"}"#.to_string()];
    trace::settle(dir.path(), "a_test", &lines, true).expect("written");
    assert_eq!(
        trace::settle(dir.path(), "a_test", &lines, false),
        Ok(()),
        "the same trace compares equal"
    );
}

#[test]
fn a_written_trace_is_written_again_over_the_old_one() {
    let dir = tempfile::tempdir().expect("dir");
    trace::settle(dir.path(), "a_test", &[start_line()], true).expect("written");
    let lines = vec![start_line(), r#"{"e": "stop"}"#.to_string()];
    trace::settle(dir.path(), "a_test", &lines, true).expect("written again");
    assert_eq!(
        trace::settle(dir.path(), "a_test", &lines, false),
        Ok(()),
        "the new trace replaced the old one"
    );
}

#[test]
fn recording_ends_with_finish() {
    lines_of(|| {});
    assert!(!trace::recording(), "finish ends the recording");
}

#[test]
fn a_traced_body_is_run_once() {
    let dir = tempfile::tempdir().expect("dir");
    let mut runs = 0;
    trace::traced_in(dir.path(), "a_test", true, || runs += 1);
    assert_eq!(runs, 1, "the body ran once");
}

#[test]
fn a_traced_body_writes_its_events() {
    let dir = tempfile::tempdir().expect("dir");
    trace::traced_in(dir.path(), "a_test", true, || trace::emit(Event::Admin));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a_test.jsonl")).expect("read"),
        format!("{}\n{}\n", start_line(), r#"{"e": "admin"}"#),
        "the start and the admin record"
    );
}

#[test]
fn the_traces_live_beside_the_model() {
    let dir = trace::traces_dir();
    assert!(
        dir.ends_with("docs/formal/traces"),
        "the model's traces directory: {}",
        dir.display()
    );
    assert!(
        dir.join("../AuditChainTrace.tla").exists(),
        "the trace spec is beside it: {}",
        dir.display()
    );
}

#[test]
fn an_event_emitted_when_true_is_recorded() {
    let lines = lines_of(|| trace::emit_when(true, Event::AdminCp));
    assert_eq!(lines[1..], [r#"{"e": "admin_cp"}"#], "recorded");
}

#[test]
fn a_start_of_the_standing_check_splits_refused_from_unchecked() {
    let named = [
        (id(1), Standing::Behind),
        (id(2), Standing::Unchecked),
        (id(3), Standing::Differs),
    ];
    assert_eq!(
        Event::start_of(&named),
        Event::Start {
            refused: vec![id(1), id(3)],
            unchecked: vec![id(2)],
        },
        "behind and differs are refused; unchecked is its own list"
    );
}

#[test]
fn a_start_of_a_whole_check_refuses_nothing() {
    assert_eq!(
        Event::start_of(&[]),
        Event::Start {
            refused: Vec::new(),
            unchecked: Vec::new(),
        },
        "nothing named, nothing refused"
    );
}

// Failure.

#[test]
fn an_event_emitted_when_false_is_dropped() {
    let lines = lines_of(|| trace::emit_when(false, Event::AdminCp));
    assert_eq!(lines, vec![start_line()], "not recorded");
}

#[test]
fn a_whole_tenant_in_a_start_of_is_left_out() {
    assert_eq!(
        Event::start_of(&[(id(1), Standing::Whole)]),
        Event::Start {
            refused: Vec::new(),
            unchecked: Vec::new(),
        },
        "a whole tenant is neither refused nor unchecked"
    );
}

#[test]
#[should_panic(expected = "a tenant the trace was not told the name of")]
fn an_unnamed_tenant_is_refused() {
    lines_of(|| trace::emit(Event::Append(id(1))));
}

#[test]
#[should_panic(expected = "a tenant the trace was not told the name of")]
fn an_unnamed_tenant_in_a_start_is_refused() {
    lines_of(|| {
        trace::emit(Event::Start {
            refused: vec![id(3)],
            unchecked: Vec::new(),
        })
    });
}

#[test]
#[should_panic(expected = "restored with no copy taken")]
fn a_restore_with_no_copy_is_refused() {
    lines_of(|| {
        trace::tenant(id(1), "acme");
        trace::emit(Event::RestoreTenant(id(1)));
    });
}

#[test]
#[should_panic(expected = "restored with no copy taken")]
fn a_restore_from_another_tenants_copy_is_refused() {
    lines_of(|| {
        trace::tenant(id(1), "acme");
        trace::tenant(id(2), "beta");
        trace::copied(id(2));
        trace::emit(Event::RestoreTenant(id(1)));
    });
}

#[test]
#[should_panic(expected = "two names for one tenant")]
fn a_tenant_named_twice_is_refused() {
    lines_of(|| {
        trace::tenant(id(1), "acme");
        trace::tenant(id(1), "beta");
    });
}

#[test]
#[should_panic(expected = "one name for two tenants")]
fn a_name_given_to_two_tenants_is_refused() {
    lines_of(|| {
        trace::tenant(id(1), "acme");
        trace::tenant(id(2), "acme");
    });
}

#[test]
#[should_panic(expected = "already recording")]
fn a_second_start_is_refused() {
    trace::start();
    trace::start();
}

#[test]
#[should_panic(expected = "not recording")]
fn a_finish_with_no_start_is_refused() {
    trace::finish();
}

#[test]
fn a_trace_that_differs_from_its_file_is_refused() {
    let dir = tempfile::tempdir().expect("dir");
    trace::settle(dir.path(), "a_test", &[start_line()], true).expect("written");
    let lines = vec![start_line(), r#"{"e": "admin"}"#.to_string()];
    let error = trace::settle(dir.path(), "a_test", &lines, false).expect_err("differs");
    assert!(
        error.contains("line 2"),
        "the first line that differs is named: {error}"
    );
}

#[test]
fn a_changed_line_is_named_by_its_number() {
    let dir = tempfile::tempdir().expect("dir");
    let old = vec![start_line(), r#"{"e": "admin"}"#.to_string()];
    trace::settle(dir.path(), "a_test", &old, true).expect("written");
    let new = vec![start_line(), r#"{"e": "stop"}"#.to_string()];
    let error = trace::settle(dir.path(), "a_test", &new, false).expect_err("differs");
    assert!(
        error.contains("line 2") && error.contains("stop") && error.contains("admin"),
        "both versions of line 2 are shown: {error}"
    );
}

#[test]
fn a_missing_trace_file_is_refused_with_how_to_write_it() {
    let dir = tempfile::tempdir().expect("dir");
    let error = trace::settle(dir.path(), "a_test", &[start_line()], false).expect_err("missing");
    assert!(
        error.contains("AUDIT_TLA_TRACES=1"),
        "the refusal says how to write it: {error}"
    );
}

#[test]
fn a_refusal_names_the_check_to_run_after_writing() {
    let dir = tempfile::tempdir().expect("dir");
    let error = trace::settle(dir.path(), "a_test", &[start_line()], false).expect_err("missing");
    assert!(
        error.contains("docs/formal/check.py"),
        "the refusal names the model check: {error}"
    );
}

#[test]
fn a_shorter_trace_than_its_file_is_refused() {
    let dir = tempfile::tempdir().expect("dir");
    let old = vec![start_line(), r#"{"e": "admin"}"#.to_string()];
    trace::settle(dir.path(), "a_test", &old, true).expect("written");
    let error = trace::settle(dir.path(), "a_test", &[start_line()], false).expect_err("shorter");
    assert!(
        error.contains("line 2"),
        "the missing line is named: {error}"
    );
}

#[test]
fn a_name_with_a_path_in_it_is_refused() {
    let dir = tempfile::tempdir().expect("dir");
    let error = trace::settle(dir.path(), "../a_test", &[start_line()], true).expect_err("path");
    assert!(error.contains("../a_test"), "the name is shown: {error}");
}

#[test]
fn a_name_kept_for_hand_written_traces_is_refused() {
    let dir = tempfile::tempdir().expect("dir");
    let error =
        trace::settle(dir.path(), "wrong-a-test", &[start_line()], true).expect_err("reserved");
    assert!(
        error.contains("wrong-"),
        "wrong- names a trace the model must refuse: {error}"
    );
}

#[test]
fn an_empty_name_is_refused() {
    let dir = tempfile::tempdir().expect("dir");
    let error = trace::settle(dir.path(), "", &[start_line()], true).expect_err("empty");
    assert!(
        error.contains("name"),
        "the refusal is about the name: {error}"
    );
}

#[test]
fn a_trace_that_cannot_be_written_is_refused() {
    let dir = tempfile::tempdir().expect("dir");
    let missing = dir.path().join("no-such-dir");
    let error = trace::settle(&missing, "a_test", &[start_line()], true).expect_err("cannot write");
    assert!(error.contains("a_test.jsonl"), "the file is named: {error}");
}

#[test]
fn a_refused_name_writes_no_file() {
    let dir = tempfile::tempdir().expect("dir");
    let _ = trace::settle(dir.path(), "wrong-a-test", &[start_line()], true);
    assert_eq!(
        std::fs::read_dir(dir.path()).expect("list").count(),
        0,
        "nothing written"
    );
}

// Edge.

#[test]
fn an_event_with_no_recording_is_dropped() {
    trace::emit(Event::Admin);
    trace::tenant(id(1), "acme");
    trace::copied(id(1));
    assert!(!trace::recording(), "emitting does not start a recording");
    assert_eq!(
        lines_of(|| {}),
        vec![start_line()],
        "nothing from before the start is kept"
    );
}

#[test]
fn each_recording_starts_empty() {
    let first = lines_of(|| {
        trace::tenant(id(1), "acme");
        trace::emit(Event::Append(id(1)));
    });
    assert_eq!(first.len(), 2, "two lines the first time");
    assert_eq!(
        lines_of(|| {}),
        vec![start_line()],
        "a new recording is new"
    );
}

#[test]
fn a_tenant_named_twice_with_the_same_name_is_one_tenant() {
    trace::start();
    trace::tenant(id(1), "acme");
    trace::tenant(id(1), "acme");
    assert_eq!(trace::names(), vec!["t1".to_string()], "one tenant");
    trace::finish();
}

#[test]
fn a_tenant_with_no_events_is_still_named() {
    trace::start();
    trace::tenant(id(1), "acme");
    assert_eq!(
        trace::names(),
        vec!["t1".to_string()],
        "a tenant the model must hold though it never acts"
    );
    trace::finish();
}

#[test]
fn a_copy_of_an_empty_tenant_restores_zero_counts() {
    let lines = lines_of(|| {
        trace::tenant(id(1), "acme");
        trace::copied(id(1));
        trace::emit(Event::Append(id(1)));
        trace::emit(Event::RestoreTenant(id(1)));
    });
    assert_eq!(
        lines.last().expect("a line"),
        r#"{"e": "restore_tenant", "t": "t1", "log": 0, "cps": 0}"#,
        "the empty copy"
    );
}

#[test]
fn a_restore_sets_the_counts_back_to_the_copy() {
    let lines = lines_of(|| {
        trace::tenant(id(1), "acme");
        trace::emit(Event::Append(id(1)));
        trace::copied(id(1));
        trace::emit(Event::Append(id(1)));
        trace::emit(Event::RestoreTenant(id(1)));
        trace::copied(id(1));
        trace::emit(Event::Append(id(1)));
        trace::emit(Event::RestoreTenant(id(1)));
    });
    assert_eq!(
        lines.last().expect("a line"),
        r#"{"e": "restore_tenant", "t": "t1", "log": 1, "cps": 0}"#,
        "a copy taken after a restore holds what the restore brought back"
    );
}

#[test]
fn the_newest_copy_is_the_one_restored() {
    let lines = lines_of(|| {
        trace::tenant(id(1), "acme");
        trace::copied(id(1));
        trace::emit(Event::Append(id(1)));
        trace::copied(id(1));
        trace::emit(Event::Append(id(1)));
        trace::emit(Event::RestoreTenant(id(1)));
    });
    assert_eq!(
        lines.last().expect("a line"),
        r#"{"e": "restore_tenant", "t": "t1", "log": 1, "cps": 0}"#,
        "the second copy"
    );
}

#[test]
fn copies_of_two_tenants_are_kept_apart() {
    let lines = lines_of(|| {
        trace::tenant(id(1), "acme");
        trace::tenant(id(2), "beta");
        trace::emit(Event::Append(id(1)));
        trace::copied(id(1));
        trace::copied(id(2));
        trace::emit(Event::Append(id(2)));
        trace::emit(Event::RestoreTenant(id(1)));
        trace::emit(Event::RestoreTenant(id(2)));
    });
    assert_eq!(
        lines[lines.len() - 2..],
        [
            r#"{"e": "restore_tenant", "t": "t1", "log": 1, "cps": 0}"#,
            r#"{"e": "restore_tenant", "t": "t2", "log": 0, "cps": 0}"#
        ],
        "each from its own copy"
    );
}

#[test]
fn a_start_with_nothing_refused_has_empty_lists() {
    let lines = lines_of(|| {
        trace::emit(Event::Start {
            refused: Vec::new(),
            unchecked: Vec::new(),
        })
    });
    assert_eq!(lines[1], start_line(), "empty lists, not missing ones");
}

#[test]
fn a_start_lists_its_tenants_by_their_trace_names() {
    let lines = lines_of(|| {
        trace::tenant(id(5), "beta");
        trace::tenant(id(9), "acme");
        trace::emit(Event::Start {
            refused: vec![id(5), id(9)],
            unchecked: Vec::new(),
        })
    });
    assert_eq!(
        lines[1], r#"{"e": "start", "refused": ["t1", "t2"], "unchecked": []}"#,
        "sorted by trace name, whatever order the code gave"
    );
}

#[test]
fn a_server_checkpoint_n_past_u32_is_written_whole() {
    let lines = lines_of(|| trace::emit(Event::ServerCp(u64::MAX)));
    assert_eq!(
        lines[1],
        format!(r#"{{"e": "server_cp", "n": {}}}"#, u64::MAX),
        "the whole number"
    );
}

#[test]
fn an_empty_trace_file_differs_from_any_trace() {
    let dir = tempfile::tempdir().expect("dir");
    std::fs::write(dir.path().join("a_test.jsonl"), "").expect("written");
    let error = trace::settle(dir.path(), "a_test", &[start_line()], false).expect_err("differs");
    assert!(
        error.contains("line 1"),
        "the first line is missing: {error}"
    );
}

#[test]
fn a_trace_file_without_its_last_newline_differs() {
    let dir = tempfile::tempdir().expect("dir");
    std::fs::write(dir.path().join("a_test.jsonl"), start_line()).expect("written");
    let error = trace::settle(dir.path(), "a_test", &[start_line()], false).expect_err("differs");
    assert!(
        error.contains("newline"),
        "a file is compared byte for byte: {error}"
    );
}

#[test]
fn every_recorded_line_is_json_with_its_event_first() {
    let lines = lines_of(|| {
        trace::tenant(id(1), "acme");
        trace::emit(Event::Append(id(1)));
        trace::emit(Event::Admin);
        trace::emit(Event::Cp(id(1)));
        trace::emit(Event::AdminCp);
        trace::emit(Event::ServerCp(1));
        trace::emit(Event::Anchor);
        trace::copied(id(1));
        trace::emit(Event::Stop);
        trace::emit(Event::RestoreTenant(id(1)));
        trace::emit(Event::RestoreServer { scps: 1 });
        trace::emit(Event::StartRefused(Standing::Behind));
    });
    for line in &lines {
        let value: serde_json::Value = serde_json::from_str(line).expect("JSON");
        assert!(value["e"].is_string(), "an event name: {line}");
        assert!(line.starts_with(r#"{"e": ""#), "the event first: {line}");
    }
}

#[test]
fn a_panicking_body_leaves_no_recording_behind() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().to_path_buf();
    let outcome = std::panic::catch_unwind(move || {
        trace::traced_in(&path, "a_test", true, || panic!("the test failed"));
    });
    assert!(outcome.is_err(), "the body's panic is passed on");
    assert!(
        !trace::recording(),
        "the next test on this thread starts clean"
    );
    assert!(
        !dir.path().join("a_test.jsonl").exists(),
        "a failed test writes no trace"
    );
}

#[test]
fn production_code_reaches_the_recorder_only_under_cfg_test() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let offenders = trace::uses_outside_cfg_test(&src);
    assert!(
        offenders.is_empty(),
        "every use of the recorder outside a test file sits under #[cfg(test)]: {offenders:?}"
    );
}

#[test]
fn the_recorder_module_is_declared_under_cfg_test() {
    let tenants = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/tenants.rs"),
    )
    .expect("read tenants.rs");
    assert!(
        tenants.contains("#[cfg(test)]\npub(crate) mod trace;\n"),
        "trace.rs is compiled only into tests"
    );
}

#[test]
fn the_use_check_finds_an_ungated_use() {
    let dir = tempfile::tempdir().expect("dir");
    std::fs::write(
        dir.path().join("a.rs"),
        "fn f() {\n    super::trace::emit(Event::Admin);\n}\n",
    )
    .expect("written");
    assert_eq!(
        trace::uses_outside_cfg_test(dir.path()).len(),
        1,
        "an emit with no #[cfg(test)] above it"
    );
}

#[test]
fn the_use_check_passes_a_gated_use() {
    let dir = tempfile::tempdir().expect("dir");
    std::fs::write(
        dir.path().join("a.rs"),
        "fn f() {\n    #[cfg(test)]\n    super::trace::emit(Event::Admin);\n}\n",
    )
    .expect("written");
    assert!(
        trace::uses_outside_cfg_test(dir.path()).is_empty(),
        "an emit under #[cfg(test)]"
    );
}

#[test]
fn the_use_check_skips_test_files() {
    let dir = tempfile::tempdir().expect("dir");
    std::fs::write(
        dir.path().join("a_tests.rs"),
        "fn f() {\n    super::trace::emit(Event::Admin);\n}\n",
    )
    .expect("written");
    std::fs::create_dir(dir.path().join("a")).expect("dir");
    std::fs::write(
        dir.path().join("a/tests.rs"),
        "fn f() {\n    trace::emit(Event::Admin);\n}\n",
    )
    .expect("written");
    assert!(
        trace::uses_outside_cfg_test(dir.path()).is_empty(),
        "files only tests compile"
    );
}

#[test]
fn the_use_check_ignores_a_longer_word_ending_in_trace() {
    let dir = tempfile::tempdir().expect("dir");
    std::fs::write(
        dir.path().join("a.rs"),
        "fn f() {\n    let b = std::backtrace::Backtrace::capture();\n}\n",
    )
    .expect("written");
    assert!(
        trace::uses_outside_cfg_test(dir.path()).is_empty(),
        "backtrace:: is not the recorder"
    );
}

#[test]
fn the_use_check_ignores_a_comment() {
    let dir = tempfile::tempdir().expect("dir");
    std::fs::write(
        dir.path().join("a.rs"),
        "// trace::emit is test-only\nfn f() {}\n",
    )
    .expect("written");
    assert!(
        trace::uses_outside_cfg_test(dir.path()).is_empty(),
        "a comment names the recorder without calling it"
    );
}

#[test]
fn the_use_check_skips_a_tests_directory() {
    let dir = tempfile::tempdir().expect("dir");
    std::fs::create_dir(dir.path().join("tests")).expect("dir");
    std::fs::write(
        dir.path().join("tests/b.rs"),
        "fn f() {\n    trace::emit(Event::Admin);\n}\n",
    )
    .expect("written");
    assert!(
        trace::uses_outside_cfg_test(dir.path()).is_empty(),
        "a module under a tests directory only tests compile"
    );
}

#[test]
fn the_use_check_reads_subdirectories() {
    let dir = tempfile::tempdir().expect("dir");
    std::fs::create_dir(dir.path().join("a")).expect("dir");
    std::fs::write(
        dir.path().join("a/b.rs"),
        "fn f() {\n    trace::emit(Event::Admin);\n}\n",
    )
    .expect("written");
    assert_eq!(
        trace::uses_outside_cfg_test(dir.path()).len(),
        1,
        "a use one directory down"
    );
}
