use cadentrix_server::{Store, execute_run, inspect_workspace};
use std::{
    fs,
    sync::{Arc, Barrier},
    thread,
};

fn fixture() -> (tempfile::TempDir, Store) {
    let directory = tempfile::tempdir().unwrap();
    let workspace = directory.path().join("project");
    fs::create_dir(&workspace).unwrap();
    fs::write(workspace.join("package.json"), "{}").unwrap();
    fs::create_dir(workspace.join("src")).unwrap();
    fs::write(workspace.join("src/main.rs"), "fn main() {}").unwrap();
    let store = Store::open(&directory.path().join("db.sqlite3"), &workspace).unwrap();
    (directory, store)
}

#[test]
fn actual_inspection_saves_report_and_complete_stage_history() {
    let (directory, store) = fixture();
    let id = store
        .create_task("Inspect project", "Inventory the project", "Standard")
        .unwrap();
    let run = store.begin_run(&id).unwrap();
    execute_run(&store, &run).unwrap();
    let task = store.get_task(&id).unwrap();
    assert_eq!(task.status, "completed");
    assert_eq!(task.step, 4);
    assert!(task.stages.iter().all(|stage| stage.state == "complete"));
    let report = task.report.unwrap();
    assert_eq!(report.file_count, 2);
    assert_eq!(report.manifests, ["package.json"]);
    assert!(report.markdown.contains("src/main.rs"));
    assert!(report.markdown.contains("no AI model was invoked"));
    assert_eq!(
        task.events
            .iter()
            .filter(|event| event.title.ends_with("completed"))
            .count(),
        4
    );
    assert!(
        task.events
            .iter()
            .all(|event| chrono::DateTime::parse_from_rfc3339(&event.timestamp).is_ok())
    );
    assert!(store.begin_run(&id).is_err());
    assert_eq!(store.active_runs().unwrap(), 0);
    drop(store);
    let reopened = Store::open(
        &directory.path().join("db.sqlite3"),
        &directory.path().join("project"),
    )
    .unwrap();
    assert_eq!(
        reopened.get_task(&id).unwrap().report.unwrap().markdown,
        report.markdown
    );
}

#[test]
fn capacity_is_atomic_for_concurrent_starts() {
    let (_directory, store) = fixture();
    let ids: Vec<_> = (0..2)
        .map(|i| {
            store
                .create_task(&format!("Task {i}"), "Inspect", "Standard")
                .unwrap()
        })
        .collect();
    let barrier = Arc::new(Barrier::new(2));
    let handles: Vec<_> = ids
        .into_iter()
        .map(|id| {
            let store = store.clone();
            let barrier = barrier.clone();
            thread::spawn(move || {
                barrier.wait();
                store.begin_run(&id)
            })
        })
        .collect();
    let results: Vec<_> = handles
        .into_iter()
        .map(|handle| handle.join().unwrap())
        .collect();
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    assert_eq!(store.active_runs().unwrap(), 1);
    let winner = results.into_iter().find_map(Result::ok).unwrap();
    assert!(store.begin_run(&winner.task_id).is_err());
    execute_run(&store, &winner).unwrap();
    assert_eq!(store.active_runs().unwrap(), 0);
}

#[test]
fn second_process_cannot_open_live_database() {
    let (directory, store) = fixture();
    assert!(Store::open(&directory.path().join("db.sqlite3"), store.workspace()).is_err());
}

#[cfg(unix)]
#[test]
fn symlinked_database_alias_cannot_bypass_process_lock() {
    let (directory, store) = fixture();
    let database = directory.path().join("db.sqlite3");
    let alias = directory.path().join("database-alias.sqlite3");
    std::os::unix::fs::symlink(&database, &alias).unwrap();

    let error = match Store::open(&alias, store.workspace()) {
        Ok(_) => panic!("aliases share one database"),
        Err(error) => error,
    };
    assert_eq!(error.code, "conflict");
}

#[test]
fn custom_database_directory_is_excluded_from_inspection() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = directory.path().join("project");
    fs::create_dir(&workspace).unwrap();
    fs::write(workspace.join("package.json"), "{}").unwrap();
    fs::write(workspace.join("README.md"), "Project").unwrap();
    let data = workspace.join("runtime-state");
    let store = Store::open(&data.join("state.sqlite3"), &workspace).unwrap();
    let id = store
        .create_task("Inspect custom data", "Inspect", "Standard")
        .unwrap();
    execute_run(&store, &store.begin_run(&id).unwrap()).unwrap();

    let report = store.get_task(&id).unwrap().report.unwrap();
    assert_eq!(report.file_count, 2);
    assert!(
        report
            .sample_files
            .iter()
            .all(|path| !path.starts_with("runtime-state/"))
    );
}

#[test]
fn database_cannot_be_rebound_to_another_workspace() {
    let (directory, store) = fixture();
    drop(store);
    let different = directory.path().join("different-project");
    fs::create_dir(&different).unwrap();
    assert!(
        Store::open(&directory.path().join("db.sqlite3"), &different).is_err(),
        "existing task database must keep its original execution scope"
    );
}

#[test]
fn equivalent_workspace_path_spellings_keep_the_original_binding() {
    let (directory, store) = fixture();
    let original = store.workspace().to_path_buf();
    let id = store
        .create_task("Keep this task", "Inspect", "Standard")
        .unwrap();
    drop(store);
    for spelling in [original.join("."), original.join("src").join("..")] {
        let reopened = Store::open(&directory.path().join("db.sqlite3"), &spelling).unwrap();
        assert_eq!(reopened.workspace(), original);
        assert_eq!(reopened.get_task(&id).unwrap().name, "Keep this task");
    }
}

#[cfg(unix)]
#[test]
fn workspace_symlink_alias_is_accepted_but_retargeting_is_rejected() {
    let (directory, store) = fixture();
    let original = store.workspace().to_path_buf();
    let alias = directory.path().join("workspace-alias");
    std::os::unix::fs::symlink(&original, &alias).unwrap();
    drop(store);
    let reopened = Store::open(&directory.path().join("db.sqlite3"), &alias).unwrap();
    assert_eq!(reopened.workspace(), original);
    drop(reopened);
    fs::remove_file(&alias).unwrap();
    let different = directory.path().join("different-project");
    fs::create_dir(&different).unwrap();
    std::os::unix::fs::symlink(&different, &alias).unwrap();
    assert!(Store::open(&directory.path().join("db.sqlite3"), &alias).is_err());
    assert!(Store::open(&directory.path().join("db.sqlite3"), &original).is_ok());
}

#[test]
fn wrong_workspace_is_rejected_before_interrupted_run_recovery() {
    let (directory, store) = fixture();
    let original = store.workspace().to_path_buf();
    let id = store
        .create_task("Keep active run", "Inspect", "Standard")
        .unwrap();
    store.begin_run(&id).unwrap();
    drop(store);
    let different = directory.path().join("different-project");
    fs::create_dir(&different).unwrap();
    let db = directory.path().join("db.sqlite3");
    assert!(Store::open(&db, &different).is_err());
    let connection = rusqlite::Connection::open(&db).unwrap();
    let status: String = connection
        .query_row("SELECT status FROM tasks WHERE id = ?1", [&id], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(
        status, "running",
        "a rejected open must not recover another workspace's run"
    );
    drop(connection);
    let reopened = Store::open(&db, &original).unwrap();
    assert_eq!(reopened.get_task(&id).unwrap().status, "interrupted");
}

#[test]
fn existing_tasks_without_workspace_identity_cannot_be_silently_adopted() {
    let (directory, store) = fixture();
    let original = store.workspace().to_path_buf();
    let id = store
        .create_task("Keep original scope", "Inspect", "Standard")
        .unwrap();
    drop(store);
    let db = directory.path().join("db.sqlite3");
    let connection = rusqlite::Connection::open(&db).unwrap();
    connection
        .execute("DROP TABLE workspace_identity", [])
        .unwrap();
    drop(connection);
    assert!(Store::open(&db, &original).is_err());
    let connection = rusqlite::Connection::open(&db).unwrap();
    let remaining: i64 = connection
        .query_row("SELECT COUNT(*) FROM tasks WHERE id = ?1", [&id], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(remaining, 1);
}

#[test]
fn interrupted_run_is_preserved_without_automatic_replay() {
    let (directory, store) = fixture();
    let id = store
        .create_task("Inspect project", "Inspect", "Standard")
        .unwrap();
    let original = store.begin_run(&id).unwrap();
    store
        .finish_stage(&original, 0, "Scope validated", None)
        .unwrap();
    drop(store);
    let reopened = Store::open(
        &directory.path().join("db.sqlite3"),
        &directory.path().join("project"),
    )
    .unwrap();
    let task = reopened.get_task(&id).unwrap();
    assert_eq!(task.status, "interrupted");
    assert_eq!(task.run_id.as_deref(), Some(original.id.as_str()));
    assert!(
        task.events
            .iter()
            .any(|event| event.title == "Run interrupted")
    );
    assert_eq!(reopened.active_runs().unwrap(), 0);
    let retry = reopened.begin_run(&id).unwrap();
    assert_ne!(retry.id, original.id);
    assert!(reopened.finish_stage(&original, 1, "stale", None).is_err());
    execute_run(&reopened, &retry).unwrap();
    assert_eq!(reopened.get_task(&id).unwrap().status, "completed");
}

#[test]
fn missing_workspace_records_failed_run_without_fake_success() {
    let (_directory, store) = fixture();
    let id = store
        .create_task("Inspect project", "Inspect", "Standard")
        .unwrap();
    let run = store.begin_run(&id).unwrap();
    fs::remove_dir_all(store.workspace()).unwrap();
    assert!(execute_run(&store, &run).is_err());
    let task = store.get_task(&id).unwrap();
    assert_eq!(task.status, "failed");
    assert!(task.report.is_none());
    assert!(task.error.is_some());
    assert!(
        !task
            .events
            .iter()
            .any(|event| event.title == "Reviewer completed")
    );
    assert_eq!(store.active_runs().unwrap(), 0);
}

#[cfg(unix)]
#[test]
fn scanner_rejects_workspace_replaced_with_symlink() {
    let (directory, store) = fixture();
    let outside = directory.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("outside-only.txt"), "outside scope").unwrap();
    fs::rename(store.workspace(), directory.path().join("original-project")).unwrap();
    std::os::unix::fs::symlink(&outside, store.workspace()).unwrap();

    let error = inspect_workspace(store.workspace())
        .expect_err("a root symlink must not produce an inventory");
    assert_eq!(error.code, "inspection_failed");
    assert!(error.message.contains("workspace"));
}

#[cfg(unix)]
#[test]
fn scanner_rejects_workspace_with_replaced_ancestor() {
    let directory = tempfile::tempdir().unwrap();
    let parent = directory.path().join("parent");
    let workspace = parent.join("project");
    fs::create_dir_all(&workspace).unwrap();
    let store = Store::open(&directory.path().join("db.sqlite3"), &workspace).unwrap();
    let outside = directory.path().join("outside");
    fs::create_dir_all(outside.join("project")).unwrap();
    fs::write(outside.join("project/outside-only.txt"), "outside scope").unwrap();
    fs::rename(&parent, directory.path().join("original-parent")).unwrap();
    std::os::unix::fs::symlink(&outside, &parent).unwrap();
    assert!(
        fs::symlink_metadata(store.workspace()).unwrap().is_dir(),
        "the root itself is still a directory"
    );

    let error =
        inspect_workspace(store.workspace()).expect_err("canonical scope must include ancestors");
    assert_eq!(error.code, "inspection_failed");
}

#[cfg(unix)]
#[test]
fn each_run_revalidates_workspace_and_persists_boundary_failure() {
    let (directory, store) = fixture();
    let completed = store
        .create_task("First inspection", "Inspect", "Standard")
        .unwrap();
    execute_run(&store, &store.begin_run(&completed).unwrap()).unwrap();
    let id = store
        .create_task("Inspect after replacement", "Inspect", "Standard")
        .unwrap();
    let outside = directory.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("outside-only.txt"), "outside scope").unwrap();
    let original = directory.path().join("original-project");
    fs::rename(store.workspace(), &original).unwrap();
    std::os::unix::fs::symlink(&outside, store.workspace()).unwrap();

    let run = store.begin_run(&id).unwrap();
    let error =
        execute_run(&store, &run).expect_err("each run must reject a changed workspace boundary");
    assert_eq!(error.code, "inspection_failed");
    let task = store.get_task(&id).unwrap();
    assert_eq!(task.status, "failed");
    assert_eq!(task.step, 0);
    assert_eq!(task.stages[0].state, "failed");
    assert!(task.report.is_none());
    assert_eq!(task.error.as_deref(), Some(error.message.as_str()));
    assert!(
        !task
            .events
            .iter()
            .any(|event| event.title.ends_with("completed"))
    );
    assert_eq!(store.active_runs().unwrap(), 0);
    let connection = rusqlite::Connection::open(directory.path().join("db.sqlite3")).unwrap();
    let (status, report): (String, Option<String>) = connection
        .query_row(
            "SELECT status, report_json FROM runs WHERE id = ?1",
            [&run.id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(status, "failed");
    assert!(report.is_none());

    fs::remove_file(store.workspace()).unwrap();
    fs::rename(&original, store.workspace()).unwrap();
    execute_run(&store, &store.begin_run(&id).unwrap()).unwrap();
    assert_eq!(store.get_task(&id).unwrap().report.unwrap().file_count, 2);
}

#[test]
fn scanner_excludes_hidden_dependencies_outputs_and_symlinks() {
    let (_directory, store) = fixture();
    for name in ["node_modules", "target", "dist", ".cadentrix", "qa"] {
        fs::create_dir(store.workspace().join(name)).unwrap();
        fs::write(store.workspace().join(name).join("excluded.txt"), "secret").unwrap();
    }
    fs::write(store.workspace().join(".env"), "SECRET=not-a-report").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("/etc", store.workspace().join("outside-link")).unwrap();
    let report = inspect_workspace(store.workspace()).unwrap();
    assert_eq!(report.file_count, 2);
    assert_eq!(report.sample_files, ["package.json", "src/main.rs"]);
    assert!(!report.partial);
}

#[test]
fn task_summaries_preserve_metadata_without_loading_reports() {
    let (_directory, store) = fixture();
    let id = store
        .create_task("Summary task", "Inspect", "Urgent")
        .unwrap();

    let summary = &store.list_tasks().unwrap()[0];
    assert_eq!(summary.id, id);
    assert_eq!(summary.name, "Summary task");
    assert_eq!(summary.priority, "Urgent");
    assert_eq!(summary.status, "ready");
    assert!(chrono::DateTime::parse_from_rfc3339(&summary.updated_at).is_ok());
}

#[test]
fn depth_limit_is_reported_as_partial_instead_of_complete_inventory() {
    let (_directory, store) = fixture();
    let deep = (0..14).fold(store.workspace().to_path_buf(), |path, _| {
        path.join("nested")
    });
    fs::create_dir_all(&deep).unwrap();
    fs::write(deep.join("too-deep.txt"), "not scanned").unwrap();
    let report = inspect_workspace(store.workspace()).unwrap();
    assert!(report.partial);
    assert!(report.notes.iter().any(|note| note.contains("depth")));
}

#[test]
fn validation_rejects_invalid_fields_and_preserves_sql_like_text() {
    let (_directory, store) = fixture();
    assert!(store.create_task("  ", "Inspect", "Standard").is_err());
    assert!(
        store
            .create_task(&"a".repeat(81), "Inspect", "Standard")
            .is_err()
    );
    assert!(store.create_task("Name", "  ", "Standard").is_err());
    assert!(store.create_task("Name", "Inspect", "Root").is_err());
    let name = "'; DROP TABLE tasks; --";
    let id = store.create_task(name, "Inspect", "Urgent").unwrap();
    assert_eq!(store.get_task(&id).unwrap().name, name);
    assert_eq!(store.list_tasks().unwrap().len(), 1);
}
