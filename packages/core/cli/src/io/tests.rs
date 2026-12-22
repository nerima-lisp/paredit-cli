use super::*;
use crate::runtime::RuntimeSettings;

#[cfg(unix)]
#[test]
fn anchored_artifact_rejects_existing_and_concurrent_change() {
    let dir = fs::canonicalize(test_directory("anchored-artifact-conflict"))
        .expect("canonical directory");
    let path = dir.join("artifact.json");
    let directory = Arc::new(
        cap_std::fs::Dir::open_ambient_dir(&dir, cap_std::ambient_authority())
            .expect("open directory"),
    );
    fs::write(&path, "original").expect("original");
    assert!(
        write_artifact_anchored(
            path.clone(),
            directory.clone(),
            "artifact.json".into(),
            "new".into(),
            None
        )
        .is_err()
    );
    assert_eq!(fs::read_to_string(&path).expect("read"), "original");
    let expected = ExpectedWriteTarget::from_metadata_and_content(
        &fs::metadata(&path).expect("metadata"),
        "original",
    )
    .expect("expected");
    let changed = path.clone();
    let _hook = install_before_existing_target_replace_hook(path.clone(), move || {
        fs::write(changed, "concurrent").expect("concurrent update");
    });
    assert!(
        write_artifact_anchored(
            path.clone(),
            directory,
            "artifact.json".into(),
            "new".into(),
            Some(expected)
        )
        .is_err()
    );
    assert_eq!(fs::read_to_string(&path).expect("read"), "concurrent");
    fs::remove_dir_all(dir).expect("cleanup");
}

#[cfg(unix)]
#[test]
fn anchored_artifact_delete_requires_unchanged_file() {
    let dir =
        fs::canonicalize(test_directory("anchored-artifact-delete")).expect("canonical directory");
    let path = dir.join("artifact.json");
    let directory = Arc::new(
        cap_std::fs::Dir::open_ambient_dir(&dir, cap_std::ambient_authority())
            .expect("open directory"),
    );
    write_artifact_anchored(
        path.clone(),
        directory.clone(),
        "artifact.json".into(),
        "old".into(),
        None,
    )
    .expect("create");
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(
        fs::metadata(&path)
            .expect("artifact metadata")
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    let expected = ExpectedWriteTarget::from_metadata_and_content(
        &fs::metadata(&path).expect("metadata"),
        "old",
    )
    .expect("expected");
    fs::write(&path, "changed").expect("change");
    assert!(
        delete_artifact_anchored(
            path.clone(),
            directory.clone(),
            "artifact.json".into(),
            expected
        )
        .is_err()
    );
    assert_eq!(fs::read_to_string(&path).expect("read"), "changed");
    let current = ExpectedWriteTarget::from_metadata_and_content(
        &fs::metadata(&path).expect("metadata"),
        "changed",
    )
    .expect("expected");
    delete_artifact_anchored(path.clone(), directory, "artifact.json".into(), current)
        .expect("delete");
    assert!(!path.exists());
    fs::remove_dir_all(dir).expect("cleanup");
}

#[cfg(unix)]
#[test]
fn symlink_ancestor_walk_handles_parent_components() {
    use std::os::unix::fs::symlink;
    let dir = fs::canonicalize(test_directory("ancestor-parent")).expect("canonical directory");
    fs::create_dir(dir.join("a")).expect("a");
    fs::create_dir(dir.join("b")).expect("b");
    symlink(dir.join("a"), dir.join("link")).expect("link");
    refuse_symlinked_ancestors(&dir.join("a/../b")).expect("plain parent traversal");
    assert!(refuse_symlinked_ancestors(&dir.join("link/../b")).is_err());
    fs::remove_dir_all(dir).expect("cleanup");
}

#[cfg(unix)]
#[test]
fn staged_and_backup_modes_match_original_and_new_mode_follows_umask() {
    use std::os::unix::fs::PermissionsExt;
    let directory = test_directory("staging-mode-contract");
    let original = directory.join("existing.lisp");
    fs::write(&original, "(old)").expect("write original");
    fs::set_permissions(&original, fs::Permissions::from_mode(0o754)).expect("set original mode");
    let existing = stage_write_target(original, "(new)".to_owned()).expect("stage existing");
    for path in [&existing.staged_path, &existing.backup_path] {
        assert_eq!(
            fs::metadata(path)
                .expect("artifact metadata")
                .permissions()
                .mode()
                & 0o777,
            0o754
        );
    }
    let reference = directory.join("reference.lisp");
    fs::write(&reference, "(reference)").expect("create umask reference");
    let expected = fs::metadata(&reference)
        .expect("reference metadata")
        .permissions()
        .mode()
        & 0o777;
    let fresh = stage_write_target(directory.join("new.lisp"), "(new)".to_owned())
        .expect("stage new target");
    assert_eq!(
        fs::metadata(&fresh.staged_path)
            .expect("new staging metadata")
            .permissions()
            .mode()
            & 0o777,
        expected
    );
    drop((existing, fresh));
    fs::remove_dir_all(directory).expect("cleanup");
}

#[cfg(unix)]
#[test]
fn anchored_lock_never_touches_replacement_parent() {
    use std::os::unix::fs::symlink;
    let base = fs::canonicalize(test_directory("anchored-lock-parent-swap")).expect("base");
    let original = base.join("original");
    let moved = base.join("moved");
    let outside = base.join("outside");
    fs::create_dir(&original).expect("original directory");
    fs::create_dir(&outside).expect("outside directory");
    let target = original.join("target.lisp");
    let (parent, _) = open_anchored_parent(&target).expect("retain parent");
    let lock = acquire_write_lock_anchored(&parent, &target).expect("lock");
    fs::rename(&original, &moved).expect("move parent");
    symlink(&outside, &original).expect("replace parent");
    let external_lock = outside.join(".target.lisp.paredit-lock");
    fs::write(&external_lock, "sentinel").expect("external lock");
    drop(lock);
    assert_eq!(
        fs::read_to_string(&external_lock).expect("external lock"),
        "sentinel"
    );
    let other = original.join("other.lisp");
    assert!(acquire_write_lock_anchored(&parent, &other).is_err());
    assert!(!outside.join(".other.lisp.paredit-lock").exists());
    fs::remove_dir_all(base).expect("cleanup");
}

#[cfg(unix)]
#[test]
fn anchored_lock_recovers_stale_lock() {
    let dir = fs::canonicalize(test_directory("anchored-stale-lock")).expect("directory");
    let target = dir.join("source.lisp");
    let lock_path = write_lock_path(&target);
    fs::write(&lock_path, "2147483647\n").expect("stale lock");
    let (parent, _) = open_anchored_parent(&target).expect("retain parent");
    let lock = acquire_write_lock_anchored(&parent, &target).expect("recover stale lock");
    drop(lock);
    assert!(lock_path.exists());
    fs::remove_dir_all(dir).expect("cleanup");
}

#[cfg(unix)]
#[test]
fn anchored_lock_release_preserves_concurrently_replaced_lock() {
    let dir = fs::canonicalize(test_directory("anchored-lock-replacement")).expect("directory");
    let target = dir.join("source.lisp");
    let lock_path = write_lock_path(&target);
    let (parent, _) = open_anchored_parent(&target).expect("parent");
    let lock = acquire_write_lock_anchored(&parent, &target).expect("lock");
    fs::remove_file(&lock_path).expect("remove old lock");
    fs::write(&lock_path, "new owner\n").expect("new lock");
    assert!(lock.validate().is_err());
    drop(lock);
    assert_eq!(
        fs::read_to_string(&lock_path).expect("new lock remains"),
        "new owner\n"
    );
    fs::remove_dir_all(dir).expect("cleanup");
}

#[cfg(unix)]
#[test]
fn xattr_unsupported_errors_are_classified_as_such() {
    for code in [libc::ENOTSUP, libc::EOPNOTSUPP, libc::ENOSYS] {
        assert!(is_xattr_unsupported(&io::Error::from_raw_os_error(code)));
    }
    assert!(is_xattr_unsupported(&io::Error::from(
        ErrorKind::Unsupported
    )));
    assert!(!is_xattr_unsupported(&io::Error::from_raw_os_error(
        libc::EACCES
    )));
    assert!(!is_xattr_unsupported(&io::Error::from_raw_os_error(
        libc::EPERM
    )));
}

#[cfg(unix)]
#[test]
fn directory_sync_unsupported_errors_are_classified_as_such() {
    for code in [
        libc::EBADF,
        libc::EINVAL,
        libc::ENOTSUP,
        libc::EOPNOTSUPP,
        libc::ENOSYS,
    ] {
        assert!(is_dir_sync_unsupported(&io::Error::from_raw_os_error(code)));
    }
    assert!(!is_dir_sync_unsupported(&io::Error::from_raw_os_error(
        libc::EIO
    )));
    assert!(!is_dir_sync_unsupported(&io::Error::from_raw_os_error(
        libc::ENOSPC
    )));
}

/// Runs `stage_write_target_portable`/`stage_and_apply_portable` directly.
///
/// These are the functions [`write_files_transactionally`] dispatches to
/// on a non-unix target; on this platform, the dispatch itself still picks
/// the capability-anchored unix path (that is what production should do),
/// so exercising the portable path here means calling it directly rather
/// than through the public `write_*` entry points. That is also why these
/// tests, and the functions they cover, are compiled under
/// `cfg(any(not(unix), test))` rather than plain `cfg(not(unix))`: a real
/// non-unix build reaches this code through production dispatch, and a
/// unix test build reaches it only here.
#[cfg(any(not(unix), test))]
#[test]
fn portable_write_creates_a_new_file() {
    let directory = test_directory("portable-new-file");
    let target = directory.join("new.lisp");

    stage_and_apply_portable(
        vec![(target.clone(), "(new)".to_owned(), None)],
        |(path, content, expected)| stage_write_target_portable(path, content, expected),
    )
    .expect("portable write of a new file");

    assert_eq!(
        fs::read_to_string(&target).expect("read new target"),
        "(new)"
    );
    let entries = fs::read_dir(&directory)
        .expect("read test directory")
        .map(|entry| entry.expect("read directory entry").file_name())
        .collect::<Vec<_>>();
    assert_eq!(entries, [OsString::from("new.lisp")]);
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(any(not(unix), test))]
#[test]
fn portable_write_replaces_an_existing_file_and_cleans_up_the_backup() {
    let directory = test_directory("portable-replace-existing");
    let target = directory.join("existing.lisp");
    fs::write(&target, "(old)").expect("write existing target");

    stage_and_apply_portable(
        vec![(target.clone(), "(new)".to_owned(), None)],
        |(path, content, expected)| stage_write_target_portable(path, content, expected),
    )
    .expect("portable write over an existing file");

    assert_eq!(
        fs::read_to_string(&target).expect("read replaced target"),
        "(new)"
    );
    let entries = fs::read_dir(&directory)
        .expect("read test directory")
        .map(|entry| entry.expect("read directory entry").file_name())
        .collect::<Vec<_>>();
    assert_eq!(entries, [OsString::from("existing.lisp")]);
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(any(not(unix), test))]
#[test]
fn portable_expected_target_uses_original_bytes() {
    let directory = test_directory("portable-original-bytes");
    let target = directory.join("target.lisp");
    let original = b"(\x82\xa0)";
    fs::write(&target, original).expect("write non-UTF-8 bytes");
    let metadata = fs::metadata(&target).expect("inspect target");
    let expected =
        ExpectedWriteTarget::from_metadata_and_bytes(&metadata, original).expect("capture bytes");
    let staged = stage_write_target_portable(target, "(new)".to_owned(), Some(expected))
        .expect("matching original bytes must pass staging");
    drop(staged);
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(any(not(unix), test))]
#[test]
fn portable_write_refuses_a_target_changed_since_parsing() {
    let directory = test_directory("portable-target-changed");
    let target = directory.join("target.lisp");
    fs::write(&target, "(old)").expect("write parsed target");
    let (_, expected) = read_text_file_with_expected_target(&target, MAX_SOURCE_INPUT_BYTES)
        .expect("read expected target");
    fs::write(&target, "(edited elsewhere)").expect("edit target after parsing");

    let error = stage_write_target_portable(target.clone(), "(new)".to_owned(), Some(expected))
        .expect_err("a target edited after parsing must be refused");

    assert!(error.chain().contains("changed since parsing"));
    assert_eq!(
        fs::read_to_string(&target).expect("read target"),
        "(edited elsewhere)"
    );
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(any(not(unix), test))]
#[test]
fn portable_write_refuses_a_target_replaced_since_parsing() {
    let directory = test_directory("portable-target-replaced");
    let target = directory.join("target.lisp");
    let preserved = directory.join("parsed-target.lisp");
    fs::write(&target, "(old)").expect("write parsed target");
    let (text, expected) = read_text_file_with_expected_target(&target, MAX_SOURCE_INPUT_BYTES)
        .expect("read expected target");
    fs::rename(&target, &preserved).expect("retain parsed identity");
    fs::write(&target, &text).expect("replace target with identical content");

    let error = stage_write_target_portable(target.clone(), "(new)".to_owned(), Some(expected))
        .expect_err("a different file at the same path must be refused");

    assert!(error.chain().contains("replaced since parsing"));
    assert_eq!(fs::read_to_string(&target).expect("read target"), "(old)");
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(any(not(unix), test))]
#[test]
fn portable_write_refuses_a_target_removed_since_parsing() {
    let directory = test_directory("portable-target-removed");
    let target = directory.join("target.lisp");
    fs::write(&target, "(old)").expect("write parsed target");
    let (_, expected) = read_text_file_with_expected_target(&target, MAX_SOURCE_INPUT_BYTES)
        .expect("read expected target");
    fs::remove_file(&target).expect("remove parsed target");

    let error = stage_write_target_portable(target.clone(), "(new)".to_owned(), Some(expected))
        .expect_err("a target removed after parsing must be refused");

    assert!(error.chain().contains("removed since parsing"));
    assert!(!target.exists());
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(any(not(unix), test))]
#[test]
fn portable_write_rolls_back_every_target_when_one_fails_to_stage() {
    let directory = test_directory("portable-rollback");
    let first = directory.join("first.lisp");
    let second = directory.join("second.lisp");
    fs::write(&first, "(old1)").expect("write first target");
    fs::write(&second, "(old2)").expect("write second target");
    let (_, stale_expected) = read_text_file_with_expected_target(&second, MAX_SOURCE_INPUT_BYTES)
        .expect("read expected target");
    fs::write(&second, "(edited elsewhere)").expect("edit second target after parsing");

    let error = stage_and_apply_portable(
        vec![
            (first.clone(), "(new1)".to_owned(), None),
            (second.clone(), "(new2)".to_owned(), Some(stale_expected)),
        ],
        |(path, content, expected)| stage_write_target_portable(path, content, expected),
    )
    .expect_err("the second target's stale digest must fail the whole batch");

    assert!(error.chain().contains("changed since parsing"));
    assert_eq!(
        fs::read_to_string(&first).expect("read first target"),
        "(old1)"
    );
    assert_eq!(
        fs::read_to_string(&second).expect("read second target"),
        "(edited elsewhere)"
    );
    let mut entries = fs::read_dir(&directory)
        .expect("read test directory")
        .map(|entry| entry.expect("read directory entry").file_name())
        .collect::<Vec<_>>();
    entries.sort();
    assert_eq!(
        entries,
        [OsString::from("first.lisp"), OsString::from("second.lisp")]
    );
    fs::remove_dir_all(directory).expect("remove test directory");
}

/// Repoints `staged`'s source at a path that does not exist, so publishing
/// it fails.
///
/// Nothing in `apply_staged_writes_portable` makes `fs::rename` fail on
/// its own — every staged source it is handed was created moments earlier
/// — so the publish loop, and with it
/// [`restore_published_writes_portable`], is unreachable without staging a
/// failure deliberately. The real staged file is removed first so the
/// assertion on the directory's remaining entries stays meaningful.
#[cfg(any(not(unix), test))]
fn doom_the_publish_of(staged: &mut PortableStagedWrite) {
    fs::remove_file(&staged.staged_path).expect("remove the real staged source");
    staged.staged_path = staged.staged_path.with_file_name("never-staged.tmp");
}

#[cfg(any(not(unix), test))]
#[test]
fn portable_publish_failure_restores_an_earlier_target_from_its_backup() {
    let directory = test_directory("portable-publish-restore-backup");
    let first = directory.join("first.lisp");
    let second = directory.join("second.lisp");
    fs::write(&first, "(old1)").expect("write first target");
    fs::write(&second, "(old2)").expect("write second target");

    let first_staged = stage_write_target_portable(first.clone(), "(new1)".to_owned(), None)
        .expect("stage first target");
    assert!(
        first_staged.backup_path.is_some(),
        "an existing target must be backed up, or there is nothing to restore from"
    );
    let mut second_staged = stage_write_target_portable(second.clone(), "(new2)".to_owned(), None)
        .expect("stage second target");
    doom_the_publish_of(&mut second_staged);

    let error = apply_staged_writes_portable(vec![first_staged, second_staged])
        .expect_err("a missing staged source must fail the publish");

    assert!(error.chain().contains("failed to publish"));
    assert_eq!(
        fs::read_to_string(&first).expect("read first target"),
        "(old1)",
        "an already-published target must be restored from its backup"
    );
    assert_eq!(
        fs::read_to_string(&second).expect("read second target"),
        "(old2)"
    );
    let mut entries = fs::read_dir(&directory)
        .expect("read test directory")
        .map(|entry| entry.expect("read directory entry").file_name())
        .collect::<Vec<_>>();
    entries.sort();
    assert_eq!(
        entries,
        [OsString::from("first.lisp"), OsString::from("second.lisp")],
        "no staged or backup sibling may survive the restore"
    );
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(any(not(unix), test))]
#[test]
fn portable_publish_failure_removes_an_earlier_target_that_came_from_nothing() {
    let directory = test_directory("portable-publish-restore-new");
    let first = directory.join("first.lisp");
    let second = directory.join("second.lisp");
    fs::write(&second, "(old2)").expect("write second target");

    let first_staged = stage_write_target_portable(first.clone(), "(new1)".to_owned(), None)
        .expect("stage first target");
    assert!(
        first_staged.backup_path.is_none(),
        "a target that did not exist has nothing to back up"
    );
    let mut second_staged = stage_write_target_portable(second.clone(), "(new2)".to_owned(), None)
        .expect("stage second target");
    doom_the_publish_of(&mut second_staged);

    let error = apply_staged_writes_portable(vec![first_staged, second_staged])
        .expect_err("a missing staged source must fail the publish");

    assert!(error.chain().contains("failed to publish"));
    assert!(
        !first.exists(),
        "a target with no backup must be removed again, not left behind"
    );
    let entries = fs::read_dir(&directory)
        .expect("read test directory")
        .map(|entry| entry.expect("read directory entry").file_name())
        .collect::<Vec<_>>();
    assert_eq!(entries, [OsString::from("second.lisp")]);
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(all(unix, test))]
#[test]
fn portable_write_refuses_a_symlink_target() {
    let directory = test_directory("portable-symlink-target");
    let real = directory.join("real.lisp");
    let link = directory.join("link.lisp");
    fs::write(&real, "(old)").expect("write link destination");
    std::os::unix::fs::symlink(&real, &link).expect("create symlink target");

    let error = stage_write_target_portable(link.clone(), "(new)".to_owned(), None)
        .expect_err("a symlinked target must be refused");

    assert!(error.chain().contains("refusing to write symlink"));
    assert_eq!(
        fs::read_to_string(&real).expect("read link destination"),
        "(old)"
    );
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(all(unix, test))]
#[test]
fn refuse_symlinked_ancestors_detects_a_symlinked_directory_above_the_immediate_parent() {
    let directory = test_directory("symlinked-ancestor");
    let real_subdirectory = directory.join("real");
    fs::create_dir(&real_subdirectory).expect("create real ancestor directory");
    let linked_subdirectory = directory.join("linked");
    std::os::unix::fs::symlink(&real_subdirectory, &linked_subdirectory)
        .expect("create symlinked ancestor directory");

    // `nested` need not exist: only the ancestors of the path handed in are
    // walked, the same way `open_anchored_parent`'s own `O_NOFOLLOW` open
    // already covers the last component on its own.
    let error = refuse_symlinked_ancestors(&linked_subdirectory.join("nested"))
        .expect_err("a symlinked grandparent directory must be refused");

    assert!(error.chain().contains("symlinked ancestor directory"));
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(all(unix, test))]
#[test]
fn refuse_symlinked_ancestors_allows_a_chain_of_plain_directories() {
    let directory = test_directory("plain-ancestor-chain");
    // Canonicalized because `test_directory` lives under the process
    // temporary directory, which is itself a symlink on macOS
    // (`/tmp` -> `/private/tmp`) — exactly the kind of ancestor this
    // check exists to catch, so the "nothing to refuse" case has to be
    // built on the resolved path rather than the symlinked one.
    let directory = fs::canonicalize(&directory).expect("canonicalize test directory");
    let nested = directory.join("a").join("b");
    fs::create_dir_all(&nested).expect("create plain nested directories");

    refuse_symlinked_ancestors(&nested).expect("a chain with no symlinks must be allowed");

    fs::remove_dir_all(directory).expect("remove test directory");
}

#[test]
fn a_second_write_lock_on_the_same_target_is_refused() {
    let directory = test_directory("write-lock-conflict");
    let target = directory.join("target.lisp");

    let first = acquire_write_lock(&target).expect("acquire the first lock");
    let error = acquire_write_lock(&target).expect_err("a second concurrent lock must be refused");
    assert!(error.chain().contains("holds its write lock"));

    drop(first);
    acquire_write_lock(&target).expect("the lock is free once the holder drops it");

    fs::remove_dir_all(directory).expect("remove test directory");
}

#[test]
fn a_write_lock_is_released_once_dropped() {
    let directory = test_directory("write-lock-release");
    let target = directory.join("target.lisp");
    let lock_path = write_lock_path(&target);

    let lock = acquire_write_lock(&target).expect("acquire lock");
    assert!(lock_path.exists());
    drop(lock);
    #[cfg(unix)]
    assert!(lock_path.exists());
    #[cfg(not(unix))]
    assert!(!lock_path.exists());

    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn an_unlocked_existing_lock_file_can_be_reused() {
    let directory = test_directory("write-lock-stale");
    let target = directory.join("target.lisp");
    let lock_path = write_lock_path(&target);
    fs::write(&lock_path, "2147483647\n").expect("write a stale lock file");

    acquire_write_lock(&target).expect("a lock left by a dead process must not block");

    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn a_lock_held_by_this_process_cannot_be_reacquired() {
    let directory = test_directory("write-lock-live");
    let target = directory.join("target.lisp");

    let lock = acquire_write_lock(&target).expect("acquire lock");
    let error =
        acquire_write_lock(&target).expect_err("a lock held by a live process must persist");
    assert!(error.chain().contains("holds its write lock"));

    drop(lock);
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[test]
fn check_writable_reports_a_new_file_as_writable_without_creating_it() {
    let directory = test_directory("check-writable-new");
    let target = directory.join("new.lisp");

    let check = check_writable(target.clone());

    assert!(!check.target_existed);
    assert!(check.writable);
    assert!(check.reason.is_none());
    assert!(!target.exists(), "the probe must not create the target");
    #[cfg(unix)]
    assert!(write_lock_path(&target).is_file());
    // The unix cleanup path may leave its `.paredit.cleanup` quarantine
    // directory behind (it deliberately outlives one batch — see
    // `source_entry_names` below) — everything *else* must be gone.
    let entries: Vec<_> = fs::read_dir(&directory)
        .expect("read test directory")
        .map(|entry| entry.expect("read directory entry").file_name())
        .filter(|name| name != ".paredit.cleanup" && name != ".new.lisp.paredit-lock")
        .collect();
    assert_eq!(entries, Vec::<OsString>::new());
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[test]
fn check_writable_reports_an_existing_file_as_writable_and_preserves_its_content() {
    let directory = test_directory("check-writable-existing");
    let target = directory.join("existing.lisp");
    fs::write(&target, "(untouched)").expect("write existing target");

    let check = check_writable(target.clone());

    assert!(check.target_existed);
    assert!(check.writable);
    assert!(check.reason.is_none());
    #[cfg(unix)]
    assert!(write_lock_path(&target).is_file());
    assert_eq!(
        fs::read_to_string(&target).expect("read target"),
        "(untouched)",
        "the probe must not modify the existing target's content"
    );
    let entries: Vec<_> = fs::read_dir(&directory)
        .expect("read test directory")
        .map(|entry| entry.expect("read directory entry").file_name())
        .filter(|name| name != ".paredit.cleanup" && name != ".existing.lisp.paredit-lock")
        .collect();
    assert_eq!(entries, [OsString::from("existing.lisp")]);
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn a_probe_stages_an_existing_target_without_copying_it() {
    let directory = test_directory("probe-skips-backup");
    let target = directory.join("existing.lisp");
    fs::write(&target, "(untouched)").expect("write existing target");

    let staged = stage_write_target_with_intent(
        target.clone(),
        "xxxxxxxxxxx".to_owned(),
        None,
        StagingIntent::Probe,
    )
    .expect("stage probe");

    assert!(staged.existed);
    assert!(
        !staged.has_backup(),
        "a probe never publishes, so copying the original buys nothing"
    );
    assert!(
        !staged.backup_path.exists(),
        "the skipped backup must not exist on disk"
    );

    let mut errors = Vec::new();
    cleanup_unapplied_write(&staged, &mut errors);
    assert_eq!(
        errors,
        Vec::<String>::new(),
        "cleanup must not report a backup that was deliberately never made"
    );
    drop(staged);
    assert_eq!(
        fs::read_to_string(&target).expect("read target"),
        "(untouched)"
    );
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(any(not(unix), test))]
#[test]
fn a_portable_probe_stages_an_existing_target_without_copying_it() {
    let directory = test_directory("portable-probe-skips-backup");
    let target = directory.join("existing.lisp");
    fs::write(&target, "(untouched)").expect("write existing target");

    let staged = stage_write_target_portable_with_intent(
        target.clone(),
        "xxxxxxxxxxx".to_owned(),
        None,
        StagingIntent::Probe,
    )
    .expect("stage probe");

    assert!(staged.backup_path.is_none());
    cleanup_unstaged_writes_portable(std::slice::from_ref(&staged));
    drop(staged);
    assert_eq!(
        fs::read_to_string(&target).expect("read target"),
        "(untouched)"
    );
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn check_writable_reports_a_symlinked_target_as_not_writable() {
    let directory = test_directory("check-writable-symlink");
    let real = directory.join("real.lisp");
    let link = directory.join("link.lisp");
    fs::write(&real, "(old)").expect("write link destination");
    std::os::unix::fs::symlink(&real, &link).expect("create symlink target");

    let check = check_writable(link);

    assert!(!check.writable);
    assert!(
        check
            .reason
            .as_deref()
            .is_some_and(|reason| reason.contains("refusing to write symlink"))
    );
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[test]
fn check_writable_reports_a_locked_target_as_not_writable() {
    let directory = test_directory("check-writable-locked");
    let target = directory.join("target.lisp");

    let lock = acquire_write_lock(&target).expect("acquire lock");
    let check = check_writable(target);
    assert!(!check.writable);
    assert!(
        check
            .reason
            .as_deref()
            .is_some_and(|reason| reason.contains("holds its write lock"))
    );

    drop(lock);
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn no_replace_publication_preserves_a_concurrently_created_target() {
    let directory = test_directory("no-replace-publication-conflict");
    let target_path = directory.join("new.lisp");
    let staged = stage_write_target(target_path.clone(), "(new)".to_owned()).expect("stage target");
    fs::write(&target_path, "(concurrent)").expect("publish concurrent target");

    let error = replace_file(
        ReplaceFileRequest {
            parent: &staged.parent,
            source_name: &staged.staged_name,
            target_name: &staged.target_name,
            source_path: &staged.staged_path,
            target_path: &staged.path,
            publication_state_uncertain: Some(&staged.publication_state_uncertain),
        },
        ReplaceTargetExpectation::Missing,
    )
    .expect_err("concurrent target must not be replaced");

    assert_eq!(error.kind(), ErrorKind::AlreadyExists);
    assert_eq!(
        fs::read_to_string(&target_path).expect("read concurrent target"),
        "(concurrent)"
    );
    assert_eq!(
        fs::read_to_string(&staged.staged_path).expect("read retained staging file"),
        "(new)"
    );

    let mut cleanup_errors = Vec::new();
    cleanup_unapplied_write(&staged, &mut cleanup_errors);
    assert!(cleanup_errors.is_empty(), "{cleanup_errors:?}");

    fs::remove_dir_all(directory).expect("remove test directory");
}

// --- multi-file atomicity ---
//
// The writer stages every file, then applies every file, and rolls back on
// the way out of either phase. Section I item I3 of the feature catalogue
// asks for "transaction and rollback" across a multi-file write, and the
// implementation has always had it; what was missing is a statement of the
// property that fails when someone reorders those two phases. The three
// tests below are that statement, one per phase where a batch can die.

/// A file that would not reparse kills the batch before any file is even
/// staged. Central invariant: paredit never persists an unbalanced
/// document, and never half-persists a balanced one alongside it.
#[cfg(unix)]
#[test]
fn a_batch_containing_an_unparsable_output_writes_nothing() {
    let directory = test_directory("batch-unparsable");
    let good = directory.join("good.lisp");
    let bad = directory.join("bad.lisp");
    fs::write(&good, "(a)\n").expect("write first target");
    fs::write(&bad, "(b)\n").expect("write second target");

    let error = write_files_with_rollback([
        (good.clone(), "(a2)\n".to_owned(), Dialect::CommonLisp),
        (bad.clone(), "(unbalanced\n".to_owned(), Dialect::CommonLisp),
    ])
    .expect_err("an unparsable member must fail the batch");

    assert!(
        error.to_string().contains("does not reparse"),
        "unexpected error: {error}"
    );
    assert_eq!(fs::read_to_string(&good).expect("read first"), "(a)\n");
    assert_eq!(fs::read_to_string(&bad).expect("read second"), "(b)\n");
    assert_eq!(directory_entry_names(&directory), ["bad.lisp", "good.lisp"]);
    fs::remove_dir_all(directory).expect("remove test directory");
}

/// The reparse guard names the member that actually failed, at every
/// worker count.
///
/// The unparsable member sits in the middle of the batch on purpose. A
/// chunk-to-index mapping that is off by one, or one that reports the
/// index within a worker's slice rather than within the batch, still names
/// *a* file and still fails the batch — only a failure that is neither
/// first nor last distinguishes the right file from a plausible wrong one.
#[test]
fn the_reparse_guard_names_the_failing_member_at_every_worker_count() {
    const BATCH: usize = 16;
    const FAILING: usize = 9;

    let paths = (0..BATCH)
        .map(|index| PathBuf::from(format!("member-{index}.lisp")))
        .collect::<Vec<_>>();
    let contents = (0..BATCH)
        .map(|index| {
            if index == FAILING {
                "(unbalanced\n".to_owned()
            } else {
                format!("(form {index})\n")
            }
        })
        .collect::<Vec<_>>();
    let files = paths
        .iter()
        .zip(contents.iter())
        .map(|(path, content)| (path, content, Dialect::CommonLisp))
        .collect::<Vec<_>>();

    for workers in 1..=BATCH + 1 {
        let workers = NonZeroUsize::new(workers).expect("positive test worker count");
        assert_eq!(
            first_unparsable_index(&files, workers),
            Some(FAILING),
            "workers = {workers}"
        );
    }
}

/// Two unparsable members name the earlier one, at every worker count.
///
/// The serial loop this replaced stopped at the first failure, so the
/// batch was named after it; whichever worker finishes first must not
/// change that.
#[test]
fn the_reparse_guard_reports_the_earliest_failure_not_the_fastest() {
    const BATCH: usize = 20;
    const FAILING: [usize; 2] = [3, 17];

    let paths = (0..BATCH)
        .map(|index| PathBuf::from(format!("member-{index}.lisp")))
        .collect::<Vec<_>>();
    let contents = (0..BATCH)
        .map(|index| {
            if FAILING.contains(&index) {
                "(unbalanced\n".to_owned()
            } else {
                format!("(form {index})\n")
            }
        })
        .collect::<Vec<_>>();
    let files = paths
        .iter()
        .zip(contents.iter())
        .map(|(path, content)| (path, content, Dialect::CommonLisp))
        .collect::<Vec<_>>();

    for workers in 1..=BATCH + 1 {
        let workers = NonZeroUsize::new(workers).expect("positive test worker count");
        assert_eq!(
            first_unparsable_index(&files, workers),
            Some(FAILING[0]),
            "workers = {workers}"
        );
    }
}

/// A batch where every member parses reports no failure, at every worker
/// count — including the counts that leave a worker with a short final
/// chunk or no chunk at all.
#[test]
fn the_reparse_guard_accepts_a_wholly_parsable_batch() {
    const BATCH: usize = 13;

    let paths = (0..BATCH)
        .map(|index| PathBuf::from(format!("member-{index}.lisp")))
        .collect::<Vec<_>>();
    let contents = (0..BATCH)
        .map(|index| format!("(form {index})\n"))
        .collect::<Vec<_>>();
    let files = paths
        .iter()
        .zip(contents.iter())
        .map(|(path, content)| (path, content, Dialect::CommonLisp))
        .collect::<Vec<_>>();

    for workers in 1..=BATCH + 4 {
        let workers = NonZeroUsize::new(workers).expect("positive test worker count");
        assert_eq!(
            first_unparsable_index(&files, workers),
            None,
            "workers = {workers}"
        );
    }
}

/// The same attribution through the public entry point: a mid-batch
/// unparsable member names itself in the error and no member is written.
#[cfg(unix)]
#[test]
fn a_large_batch_names_the_unparsable_member_and_writes_nothing() {
    const BATCH: usize = 12;
    const FAILING: usize = 7;

    let directory = test_directory("batch-unparsable-parallel");
    let mut targets = Vec::with_capacity(BATCH);
    for index in 0..BATCH {
        let path = directory.join(format!("member-{index}.lisp"));
        fs::write(&path, format!("(old {index})\n")).expect("write target");
        targets.push(path);
    }

    let error = write_files_with_rollback(targets.iter().enumerate().map(|(index, path)| {
        let content = if index == FAILING {
            "(unbalanced\n".to_owned()
        } else {
            format!("(new {index})\n")
        };
        (path.clone(), content, Dialect::CommonLisp)
    }))
    .expect_err("an unparsable member must fail the batch");

    let message = error.to_string();
    assert!(
        message.contains("does not reparse"),
        "unexpected: {message}"
    );
    assert!(
        message.contains(&targets[FAILING].display().to_string()),
        "the error must name the failing member, got: {message}"
    );
    for (index, path) in targets.iter().enumerate() {
        assert_eq!(
            fs::read_to_string(path).expect("read target"),
            format!("(old {index})\n")
        );
    }
    fs::remove_dir_all(directory).expect("remove test directory");
}

/// A member that cannot be staged aborts the batch and removes the staging
/// artifacts of the members that were staged before it.
#[cfg(unix)]
#[test]
fn a_batch_that_fails_while_staging_leaves_no_file_touched() {
    let directory = test_directory("batch-stage-failure");
    let good = directory.join("good.lisp");
    let link_target = directory.join("elsewhere.lisp");
    let symlinked = directory.join("linked.lisp");
    fs::write(&good, "(a)\n").expect("write first target");
    fs::write(&link_target, "(b)\n").expect("write link target");
    std::os::unix::fs::symlink(&link_target, &symlinked).expect("create symlink target");

    let error = write_files_with_rollback([
        (good.clone(), "(a2)\n".to_owned(), Dialect::CommonLisp),
        (symlinked.clone(), "(b2)\n".to_owned(), Dialect::CommonLisp),
    ])
    .expect_err("a symlinked target must fail the batch");

    assert!(
        error.to_string().contains("refusing to write symlink"),
        "unexpected error: {error}"
    );
    assert_eq!(fs::read_to_string(&good).expect("read first"), "(a)\n");
    assert_eq!(
        fs::read_to_string(&link_target).expect("read link target"),
        "(b)\n"
    );
    assert_eq!(
        source_entry_names(&directory),
        [
            ".good.lisp.paredit-lock",
            ".linked.lisp.paredit-lock",
            "elsewhere.lisp",
            "good.lisp",
            "linked.lisp"
        ],
        "staging artifacts from the aborted batch must be gone"
    );
    assert_eq!(
        directory_entry_names(&directory.join(CLEANUP_QUARANTINE_NAME)),
        Vec::<String>::new(),
        "the quarantine may outlive the batch, but nothing may be left in it"
    );
    fs::remove_dir_all(directory).expect("remove test directory");
}

/// The batch order is not the failure order. Whichever member fails, every
/// other member must be untouched — so the property is checked with the
/// refused file first as well as last.
#[cfg(unix)]
#[test]
fn a_batch_whose_first_member_fails_leaves_the_rest_untouched() {
    let directory = test_directory("batch-first-fails");
    let good = directory.join("good.lisp");
    let link_target = directory.join("elsewhere.lisp");
    let symlinked = directory.join("linked.lisp");
    fs::write(&good, "(a)\n").expect("write target");
    fs::write(&link_target, "(b)\n").expect("write link target");
    std::os::unix::fs::symlink(&link_target, &symlinked).expect("create symlink target");

    write_files_with_rollback([
        (symlinked.clone(), "(b2)\n".to_owned(), Dialect::CommonLisp),
        (good.clone(), "(a2)\n".to_owned(), Dialect::CommonLisp),
    ])
    .expect_err("a symlinked target must fail the batch");

    assert_eq!(fs::read_to_string(&good).expect("read target"), "(a)\n");
    assert_eq!(
        fs::read_to_string(&link_target).expect("read link target"),
        "(b)\n"
    );
    assert_eq!(
        source_entry_names(&directory),
        [
            ".linked.lisp.paredit-lock",
            "elsewhere.lisp",
            "good.lisp",
            "linked.lisp"
        ]
    );
    fs::remove_dir_all(directory).expect("remove test directory");
}

/// The phase that actually distinguishes a transaction from a loop: the
/// first file has already been published when the second fails to apply,
/// and the first must be put back from its backup.
#[cfg(unix)]
#[test]
fn a_batch_that_fails_while_applying_rolls_the_published_files_back() {
    let directory = test_directory("batch-apply-failure");
    let first = directory.join("first.lisp");
    let second = directory.join("second.lisp");
    fs::write(&first, "(a)\n").expect("write first target");
    fs::write(&second, "(b)\n").expect("write second target");

    let expected = |path: &FsPath, content: &str| {
        ExpectedWriteTarget::from_metadata_and_content(
            &fs::metadata(path).expect("read target metadata"),
            content,
        )
        .expect("build expected write target")
    };
    let first_expected = expected(&first, "(a)\n");
    let second_expected = expected(&second, "(b)\n");

    // Fires between the two applies: the second target's content changes
    // under the writer, so the digest its publication guard carries no
    // longer matches and the apply refuses — with the first file already
    // published. Changing the content in place rather than replacing the
    // inode keeps the failure to the apply phase; a new inode would also
    // block the *cleanup* of the second file, which is a different
    // property (and one the surrounding tests already cover).
    let hook_second = second.clone();
    let _guard = install_before_existing_target_replace_hook(second.clone(), move || {
        fs::write(&hook_second, "(concurrent)\n").expect("rewrite second target in place");
    });

    let error = write_files_with_rollback_expected([
        (
            first.clone(),
            "(a2)\n".to_owned(),
            first_expected,
            Dialect::CommonLisp,
        ),
        (
            second.clone(),
            "(b2)\n".to_owned(),
            second_expected,
            Dialect::CommonLisp,
        ),
    ])
    .expect_err("a target changed under the writer must fail the batch");

    assert!(
        error.chain().contains("failed to write"),
        "unexpected error: {}",
        error.chain()
    );
    assert_eq!(
        fs::read_to_string(&first).expect("read first"),
        "(a)\n",
        "the already-published file must be rolled back, not left rewritten"
    );
    assert_eq!(
        fs::read_to_string(&second).expect("read second"),
        "(concurrent)\n",
        "the concurrently written content must be preserved"
    );
    fs::remove_dir_all(directory).expect("remove test directory");
}

/// Two entries naming the same file have no well-defined result, so the
/// batch is refused rather than resolved by ordering.
#[cfg(unix)]
#[test]
fn a_batch_naming_one_file_twice_is_refused() {
    let directory = test_directory("batch-duplicate");
    let target = directory.join("target.lisp");
    fs::write(&target, "(a)\n").expect("write target");

    let error = write_files_with_rollback([
        (target.clone(), "(a2)\n".to_owned(), Dialect::CommonLisp),
        (target.clone(), "(a3)\n".to_owned(), Dialect::CommonLisp),
    ])
    .expect_err("a duplicate target must fail the batch");

    assert!(
        error.to_string().contains("duplicate write target"),
        "unexpected error: {error}"
    );
    assert_eq!(fs::read_to_string(&target).expect("read target"), "(a)\n");
    fs::remove_dir_all(directory).expect("remove test directory");
}

/// Sorted file names in a directory.
#[cfg(unix)]
fn directory_entry_names(directory: &FsPath) -> Vec<String> {
    let mut names = fs::read_dir(directory)
        .expect("read directory")
        .map(|entry| {
            entry
                .expect("read directory entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect::<Vec<_>>();
    names.sort();
    names
}

/// The same, minus the cleanup quarantine.
///
/// The quarantine directory deliberately outlives the batch that created
/// it: removing it would race with a second `paredit` recovering artifacts
/// in the same tree. What must not survive is anything *inside* it, or any
/// `.paredit-*` staging or backup sibling beside the sources.
#[cfg(unix)]
fn source_entry_names(directory: &FsPath) -> Vec<String> {
    directory_entry_names(directory)
        .into_iter()
        .filter(|name| name != CLEANUP_QUARANTINE_NAME)
        .collect()
}

#[test]
fn bounded_text_reader_rejects_oversized_input() {
    let error = read_text_with_limit(&b"12345"[..], 4, "test input")
        .expect_err("oversized input must be rejected");

    assert!(error.chain().contains("input exceeds 4 bytes"));
}

#[test]
fn bounded_text_reader_rejects_invalid_utf8() {
    let error = read_text_with_limit(&[0xff][..], 4, "test input")
        .expect_err("invalid UTF-8 must be rejected");

    assert!(error.chain().contains("not valid UTF-8"));
}

#[test]
fn decode_source_bytes_with_no_declared_encoding_is_strict_utf8() {
    let error = decode_source_bytes_as(vec![0xff], "test input", None)
        .expect_err("invalid UTF-8 must be rejected with no --encoding");
    assert!(error.chain().contains("not valid UTF-8"));
}

#[test]
fn decode_source_bytes_decodes_a_declared_legacy_encoding() {
    // ";; コメント" (a Lisp comment containing Japanese) as Shift_JIS bytes.
    let shift_jis_bytes = vec![
        0x3b, 0x3b, 0x20, 0x83, 0x52, 0x83, 0x81, 0x83, 0x93, 0x83, 0x67,
    ];
    let decoded =
        decode_source_bytes_as(shift_jis_bytes, "test input", Some(encoding_rs::SHIFT_JIS))
            .expect("valid Shift_JIS must decode");
    assert_eq!(decoded, ";; コメント");
}

#[test]
fn decode_source_bytes_rejects_bytes_invalid_in_the_declared_encoding() {
    // 0x81 is a Shift_JIS lead byte; 0x00 is not a valid trail byte for it.
    let error =
        decode_source_bytes_as(vec![0x81, 0x00], "test input", Some(encoding_rs::SHIFT_JIS))
            .expect_err("a byte sequence the declared encoding cannot represent must be rejected");
    assert!(error.chain().contains("not valid Shift_JIS"));
}

#[test]
fn declaring_utf_8_explicitly_still_permits_writes() {
    let settings = RuntimeSettings {
        source_encoding: Some(encoding_rs::UTF_8),
        ..RuntimeSettings::default()
    };
    assert!(settings.writes_are_supported());
}

#[test]
fn declaring_a_non_utf_8_encoding_blocks_writes() {
    let settings = RuntimeSettings {
        source_encoding: Some(encoding_rs::SHIFT_JIS),
        ..RuntimeSettings::default()
    };
    assert!(!settings.writes_are_supported());
}

#[test]
fn no_declared_encoding_permits_writes() {
    assert!(RuntimeSettings::default().writes_are_supported());
}

#[cfg(unix)]
#[test]
fn bounded_text_file_reader_rejects_fifo_without_blocking() {
    let directory = test_directory("bounded-reader-fifo");
    let fifo = directory.join("source.lisp");
    let status = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .expect("run mkfifo");
    assert!(status.success(), "mkfifo must succeed");

    let error = read_text_file_with_limit(&fifo, MAX_SOURCE_INPUT_BYTES)
        .expect_err("FIFO must be rejected without waiting for a writer");

    assert!(error.chain().contains("refusing non-regular input file"));
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn bounded_text_file_reader_does_not_follow_symlinks() {
    use std::os::unix::fs::symlink;

    let directory = test_directory("bounded-reader-symlink");
    let target = directory.join("target.lisp");
    let link = directory.join("source.lisp");
    fs::write(&target, "(target)").expect("write symlink target");
    symlink(&target, &link).expect("create source symlink");

    let error = open_regular_input_file(&link).expect_err("symlink input must be rejected");

    // The raw `O_NOFOLLOW` failure is ELOOP, which reads as a link cycle;
    // the caller must instead see why the link was refused.
    assert_eq!(error.kind(), ErrorKind::InvalidInput);
    assert!(
        error.to_string().contains("refusing to read symlink"),
        "unexpected error: {error}"
    );
    assert_eq!(
        fs::read_to_string(&target).expect("read symlink target"),
        "(target)"
    );
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn optional_file_reader_rejects_fifo_without_blocking() {
    let directory = test_directory("optional-reader-fifo");
    let fifo = directory.join("destination.lisp");
    let status = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .expect("run mkfifo");
    assert!(status.success(), "mkfifo must succeed");

    let error =
        read_file_or_empty(&fifo).expect_err("FIFO must be rejected without waiting for a writer");

    assert!(error.chain().contains("refusing non-regular input file"));
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn staging_rejects_fifo_swapped_between_validation_and_open_without_blocking() {
    let directory = test_directory("staging-open-race-fifo");
    let target = directory.join("target.lisp");
    let preserved = directory.join("preserved-target.lisp");
    fs::write(&target, "(third-party)").expect("write target");

    let hook_target = target.clone();
    let hook_preserved = preserved.clone();
    let operation_target = target.clone();
    let result = completes_within(move || {
        let _guard = install_before_existing_file_open_hook(operation_target.clone(), move || {
            replace_regular_file_with_fifo(&hook_target, &hook_preserved);
        });
        stage_write_target(operation_target, "(paredit)".to_owned())
            .map(|_| ())
            .map_err(|error| error.chain())
    });

    assert!(result.is_err(), "FIFO replacement must be rejected");
    assert_fifo(&target);
    assert_eq!(
        fs::read_to_string(&preserved).expect("read preserved target"),
        "(third-party)"
    );
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn apply_rejects_fifo_swapped_between_validation_and_open_without_blocking() {
    let directory = test_directory("apply-open-race-fifo");
    let target = directory.join("target.lisp");
    let preserved = directory.join("preserved-target.lisp");
    fs::write(&target, "(third-party)").expect("write target");
    let staged = stage_write_target(target.clone(), "(paredit)".to_owned()).expect("stage target");

    let hook_target = target.clone();
    let hook_preserved = preserved.clone();
    let operation_target = target.clone();
    let result = completes_within(move || {
        let _guard = install_before_existing_file_open_hook(operation_target, move || {
            replace_regular_file_with_fifo(&hook_target, &hook_preserved);
        });
        apply_staged_writes(vec![staged]).map_err(|error| error.chain())
    });

    assert!(result.is_err(), "FIFO replacement must be rejected");
    assert_fifo(&target);
    assert_eq!(
        fs::read_to_string(&preserved).expect("read preserved target"),
        "(third-party)"
    );
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn rollback_cleanup_preserves_fifo_swapped_before_reopen_without_blocking() {
    let directory = test_directory("rollback-cleanup-open-race-fifo");
    let target = directory.join("target.lisp");
    fs::write(&target, "(original)").expect("write target");
    let staged =
        stage_write_target(target.clone(), "(third-party)".to_owned()).expect("stage target");
    let staged_path = staged.staged_path.clone();
    let preserved = directory.join("preserved-staging.lisp");

    let hook_staged = staged_path.clone();
    let hook_preserved = preserved.clone();
    let operation_staged = staged_path.clone();
    let errors = completes_within(move || {
        let _guard = install_before_existing_file_open_hook(operation_staged, move || {
            replace_regular_file_with_fifo(&hook_staged, &hook_preserved);
        });
        let mut errors = Vec::new();
        cleanup_unapplied_write(&staged, &mut errors);
        errors
    });

    assert!(!errors.is_empty(), "replacement must be reported");
    assert_fifo(&staged_path);
    assert_eq!(
        fs::read_to_string(&preserved).expect("read preserved staging data"),
        "(third-party)"
    );
    assert_eq!(
        fs::read_to_string(&target).expect("read original target"),
        "(original)"
    );
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn cleanup_preserves_a_file_replaced_after_snapshot_validation() {
    let directory = test_directory("cleanup-race-replaced-staging-file");
    let target = directory.join("target.lisp");
    fs::write(&target, "(original)").expect("write target");
    let staged = stage_write_target(target.clone(), "(staged)".to_owned()).expect("stage target");
    let staged_path = staged.staged_path.clone();
    let preserved = directory.join("preserved-staging.lisp");

    let hook_staged = staged_path.clone();
    let hook_preserved = preserved.clone();
    let _guard = install_before_artifact_cleanup_hook(staged_path.clone(), move || {
        fs::rename(&hook_staged, &hook_preserved).expect("preserve validated staging file");
        fs::write(&hook_staged, "third-party content").expect("replace validated staging file");
    });

    let mut errors = Vec::new();
    cleanup_unapplied_write(&staged, &mut errors);

    assert!(
        errors.join("; ").contains("changed before cleanup"),
        "{errors:?}"
    );
    assert_eq!(
        fs::read_to_string(&staged_path).expect("read preserved replacement"),
        "third-party content"
    );
    assert_eq!(
        fs::read_to_string(&preserved).expect("read preserved staging data"),
        "(staged)"
    );
    assert_eq!(
        fs::read_to_string(&target).expect("read original target"),
        "(original)"
    );
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn expected_writer_rejects_same_content_on_a_different_inode() {
    let directory = test_directory("expected-target-replaced-inode");
    let target = directory.join("target.lisp");
    let preserved = directory.join("parsed-target.lisp");
    fs::write(&target, "(old)").expect("write parsed target");
    let (text, expected) = read_text_file_with_expected_target(&target, MAX_SOURCE_INPUT_BYTES)
        .expect("read expected target");
    fs::rename(&target, &preserved).expect("retain parsed inode");
    fs::write(&target, &text).expect("replace target with identical content");

    let error = write_files_with_rollback_expected([(
        target.clone(),
        "(new)".to_owned(),
        expected,
        Dialect::CommonLisp,
    )])
    .expect_err("different inode must be rejected");

    assert!(error.chain().contains("replaced since parsing"));
    assert_eq!(
        fs::read_to_string(&target).expect("read replacement target"),
        "(old)"
    );
    assert_eq!(
        fs::read_to_string(&preserved).expect("read parsed target"),
        "(old)"
    );
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[test]
fn read_input_dialect_tree_and_expected_target_detects_dialect_from_extension() {
    let directory = test_directory("read-dialect-tree-expected-target-detect");
    let target = directory.join("target.lisp");
    fs::write(&target, "(defun foo () 1)\n").expect("write target");

    let (input, dialect, tree, _expected) =
        read_input_dialect_tree_and_expected_target(target.clone(), None)
            .expect("read dialect tree and expected target");

    assert_eq!(input.text, "(defun foo () 1)\n");
    assert_eq!(input.file, Some(target.clone()));
    assert_eq!(dialect, Dialect::CommonLisp);
    let expected_tree = parse_document(&input, dialect).expect("parse expected tree");
    assert_eq!(tree, expected_tree);
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[test]
fn read_input_dialect_tree_and_expected_target_honors_explicit_dialect_override() {
    let directory = test_directory("read-dialect-tree-expected-target-explicit");
    // Named with a Common Lisp extension so a passing test proves the
    // explicit override actually won, rather than agreeing by accident
    // with what extension-based detection would have picked anyway.
    let target = directory.join("target.lisp");
    fs::write(&target, "(defun foo () 1)\n").expect("write target");

    let (_input, dialect, _tree, _expected) =
        read_input_dialect_tree_and_expected_target(target.clone(), Some(DialectArg::EmacsLisp))
            .expect("read dialect tree and expected target");

    assert_eq!(dialect, Dialect::EmacsLisp);
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[test]
fn read_input_dialect_tree_and_expected_target_round_trips_through_transactional_write() {
    let directory = test_directory("read-dialect-tree-expected-target-round-trip");
    let first = directory.join("first.lisp");
    let second = directory.join("second.lisp");
    fs::write(&first, "(a)\n").expect("write first target");
    fs::write(&second, "(b)\n").expect("write second target");

    let (_, _, _, first_expected) =
        read_input_dialect_tree_and_expected_target(first.clone(), None)
            .expect("read first target");
    let (_, _, _, second_expected) =
        read_input_dialect_tree_and_expected_target(second.clone(), None)
            .expect("read second target");

    write_files_with_rollback_expected([
        (
            first.clone(),
            "(a2)\n".to_owned(),
            first_expected,
            Dialect::CommonLisp,
        ),
        (
            second.clone(),
            "(b2)\n".to_owned(),
            second_expected,
            Dialect::CommonLisp,
        ),
    ])
    .expect("transactional write of both captured targets");

    assert_eq!(fs::read_to_string(&first).expect("read first"), "(a2)\n");
    assert_eq!(fs::read_to_string(&second).expect("read second"), "(b2)\n");
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[test]
fn read_input_dialect_tree_and_expected_target_write_refuses_whole_batch_when_one_target_changed() {
    let directory = test_directory("read-dialect-tree-expected-target-rollback");
    let first = directory.join("first.lisp");
    let second = directory.join("second.lisp");
    fs::write(&first, "(a)\n").expect("write first target");
    fs::write(&second, "(b)\n").expect("write second target");

    let (_, _, _, first_expected) =
        read_input_dialect_tree_and_expected_target(first.clone(), None)
            .expect("read first target");
    let (_, _, _, second_expected) =
        read_input_dialect_tree_and_expected_target(second.clone(), None)
            .expect("read second target");

    // Simulates a concurrent modification landing between the read and
    // the write: the second target's on-disk content no longer matches
    // the digest captured above.
    fs::write(&second, "(edited elsewhere)\n").expect("edit second target after reading");

    let error = write_files_with_rollback_expected([
        (
            first.clone(),
            "(a2)\n".to_owned(),
            first_expected,
            Dialect::CommonLisp,
        ),
        (
            second.clone(),
            "(b2)\n".to_owned(),
            second_expected,
            Dialect::CommonLisp,
        ),
    ])
    .expect_err("a target changed since it was read must refuse the whole batch");

    assert!(
        error.chain().contains("changed since parsing"),
        "unexpected error: {}",
        error.chain()
    );
    assert_eq!(
        fs::read_to_string(&first).expect("read first"),
        "(a)\n",
        "the untouched target must not have been published"
    );
    assert_eq!(
        fs::read_to_string(&second).expect("read second"),
        "(edited elsewhere)\n",
        "the concurrently written content must be preserved"
    );
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[test]
fn read_input_dialect_tree_and_expected_target_on_a_missing_file_reports_the_underlying_error() {
    let directory = test_directory("read-dialect-tree-expected-target-missing");
    let missing = directory.join("missing.lisp");

    let direct_error = read_text_file_with_expected_target(&missing, MAX_SOURCE_INPUT_BYTES)
        .expect_err("reading a missing file directly must fail");
    let composed_error = read_input_dialect_tree_and_expected_target(missing.clone(), None)
        .expect_err("reading a missing file through the composed helper must fail");

    assert_eq!(composed_error.to_string(), direct_error.to_string());
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[test]
fn read_input_dialect_tree_and_expected_target_propagates_a_parse_error_unmodified() {
    let directory = test_directory("read-dialect-tree-expected-target-parse-error");
    let target = directory.join("target.lisp");
    fs::write(&target, "(unbalanced\n").expect("write target");

    let composed_error = read_input_dialect_tree_and_expected_target(target.clone(), None)
        .expect_err("reading a file with unbalanced parens through the composed helper must fail");

    let input = SourceInput {
        text: "(unbalanced\n".to_owned(),
        file: Some(target.clone()),
    };
    let dialect = crate::shared::detect_dialect(&input, None);
    let direct_error =
        parse_document(&input, dialect).expect_err("parsing unbalanced parens directly must fail");

    assert_eq!(composed_error.to_string(), direct_error.to_string());
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn anchored_expected_writer_writes_through_retained_parent() {
    let directory = test_directory("anchored-expected-writer");
    let target = directory.join("target.lisp");
    fs::write(&target, "(old)").expect("write parsed target");
    let (_, expected) = read_text_file_with_expected_target(&target, MAX_SOURCE_INPUT_BYTES)
        .expect("read expected target");
    let parent_dir = Arc::new(
        cap_std::fs::Dir::open_ambient_dir(&directory, cap_std::ambient_authority())
            .expect("retain parent directory"),
    );

    write_files_with_rollback_expected_anchored(vec![AnchoredExpectedWrite {
        display_path: target.clone(),
        parent_dir,
        file_name: OsString::from("target.lisp"),
        content: "(new)".to_owned(),
        expected,
        dialect: Dialect::CommonLisp,
    }])
    .expect("write through retained parent");

    assert_eq!(
        fs::read_to_string(&target).expect("read rewritten target"),
        "(new)"
    );
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn anchored_expected_writer_rejects_replaced_ambient_parent() {
    let directory = test_directory("anchored-expected-writer-replaced-parent");
    let retained_directory = directory.with_extension("retained");
    let target = directory.join("target.lisp");
    fs::write(&target, "(old)").expect("write parsed target");
    let (_, expected) = read_text_file_with_expected_target(&target, MAX_SOURCE_INPUT_BYTES)
        .expect("read expected target");
    let parent_dir = Arc::new(
        cap_std::fs::Dir::open_ambient_dir(&directory, cap_std::ambient_authority())
            .expect("retain parent directory"),
    );
    fs::rename(&directory, &retained_directory).expect("move retained parent");
    fs::create_dir(&directory).expect("create replacement parent");
    fs::write(&target, "(third-party)").expect("write replacement target");

    let error = write_files_with_rollback_expected_anchored(vec![AnchoredExpectedWrite {
        display_path: target.clone(),
        parent_dir,
        file_name: OsString::from("target.lisp"),
        content: "(new)".to_owned(),
        expected,
        dialect: Dialect::CommonLisp,
    }])
    .expect_err("replaced ambient parent must be rejected");

    assert!(error.chain().contains("refusing replaced parent directory"));
    assert_eq!(
        fs::read_to_string(retained_directory.join("target.lisp")).expect("read retained target"),
        "(old)"
    );
    assert_eq!(
        fs::read_to_string(&target).expect("read replacement target"),
        "(third-party)"
    );
    fs::remove_dir_all(directory).expect("remove replacement directory");
    fs::remove_dir_all(retained_directory).expect("remove retained directory");
}

pub(super) fn test_directory(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "paredit-cli-{name}-{}-{}",
        std::process::id(),
        STAGED_WRITE_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&path).expect("create test directory");
    path
}

#[cfg(unix)]
fn completes_within<T: Send + 'static>(operation: impl FnOnce() -> T + Send + 'static) -> T {
    use std::sync::mpsc;
    use std::time::Duration;

    let (sender, receiver) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        let _ = sender.send(operation());
    });
    let result = receiver
        .recv_timeout(Duration::from_secs(2))
        .expect("operation must complete without blocking");
    worker.join().expect("operation thread must not panic");
    result
}

#[cfg(unix)]
fn replace_regular_file_with_fifo(path: &FsPath, preserved: &FsPath) {
    fs::rename(path, preserved).expect("preserve regular file");
    let status = std::process::Command::new("mkfifo")
        .arg(path)
        .status()
        .expect("run mkfifo");
    assert!(status.success(), "mkfifo must succeed");
}

#[cfg(unix)]
fn assert_fifo(path: &FsPath) {
    use std::os::unix::fs::FileTypeExt;

    assert!(
        fs::symlink_metadata(path)
            .expect("inspect FIFO")
            .file_type()
            .is_fifo(),
        "{} must remain a FIFO",
        path.display()
    );
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[derive(Clone, Copy)]
enum RecoveryArtifactReplacement {
    RegularFile,
    Fifo,
    Symlink,
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn assert_changed_recovery_artifact_is_preserved(
    test_name: &str,
    replacement: RecoveryArtifactReplacement,
) {
    use std::os::unix::fs::symlink;

    let directory = test_directory(test_name);
    let target = directory.join("target.lisp");
    let preserved_recovery = directory.join("preserved-recovery.lisp");
    fs::write(&target, "(old)").expect("write original target");
    let staged = stage_write_target(target.clone(), "(new)".to_owned()).expect("stage target");
    let staged_path = staged.staged_path.clone();
    let backup_path = staged.backup_path.clone();

    let hook_staged = staged_path.clone();
    let hook_preserved = preserved_recovery.clone();
    let _guard = install_before_artifact_cleanup_hook(staged_path.clone(), move || {
        fs::rename(&hook_staged, &hook_preserved).expect("preserve displaced recovery artifact");
        match replacement {
            RecoveryArtifactReplacement::RegularFile => {
                fs::write(&hook_staged, "third-party content")
                    .expect("replace recovery artifact with regular file");
            }
            RecoveryArtifactReplacement::Fifo => {
                let status = std::process::Command::new("mkfifo")
                    .arg(&hook_staged)
                    .status()
                    .expect("run mkfifo");
                assert!(status.success(), "mkfifo must succeed");
            }
            RecoveryArtifactReplacement::Symlink => {
                symlink(&hook_preserved, &hook_staged)
                    .expect("replace recovery artifact with symlink");
            }
        }
    });

    let error =
        apply_staged_writes(vec![staged]).expect_err("changed recovery artifact must fail closed");
    let report = error.chain();

    assert!(report.contains("published target"), "{report}");
    assert!(report.contains("recovery artifact"), "{report}");
    assert!(report.contains("rollback skipped"), "{report}");
    assert_eq!(fs::read_to_string(&target).expect("read target"), "(new)");
    assert_eq!(
        fs::read_to_string(&preserved_recovery).expect("read preserved recovery artifact"),
        "(old)"
    );
    assert_eq!(
        fs::read_to_string(&backup_path).expect("read retained backup"),
        "(old)"
    );
    match replacement {
        RecoveryArtifactReplacement::RegularFile => assert_eq!(
            fs::read_to_string(&staged_path).expect("read replacement regular file"),
            "third-party content"
        ),
        RecoveryArtifactReplacement::Fifo => assert_fifo(&staged_path),
        RecoveryArtifactReplacement::Symlink => {
            assert!(
                fs::symlink_metadata(&staged_path)
                    .expect("inspect replacement symlink")
                    .file_type()
                    .is_symlink()
            );
            assert_eq!(
                fs::read_link(&staged_path).expect("read replacement symlink"),
                preserved_recovery
            );
        }
    }

    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn assert_final_validation_replacement_is_quarantined(
    test_name: &str,
    replacement: RecoveryArtifactReplacement,
) {
    use std::os::unix::fs::symlink;

    let directory = test_directory(test_name);
    let target = directory.join("target.lisp");
    let preserved_recovery = directory.join("preserved-recovery.lisp");
    fs::write(&target, "(old)").expect("write original target");
    let staged = stage_write_target(target.clone(), "(new)".to_owned()).expect("stage target");
    let staged_path = staged.staged_path.clone();
    let backup_path = staged.backup_path.clone();

    let hook_staged = staged_path.clone();
    let hook_preserved = preserved_recovery.clone();
    let _guard = install_after_artifact_validation_hook(staged_path.clone(), move || {
        fs::rename(&hook_staged, &hook_preserved).expect("preserve validated recovery artifact");
        match replacement {
            RecoveryArtifactReplacement::RegularFile => {
                fs::write(&hook_staged, "third-party content")
                    .expect("replace recovery artifact with regular file");
            }
            RecoveryArtifactReplacement::Fifo => {
                let status = std::process::Command::new("mkfifo")
                    .arg(&hook_staged)
                    .status()
                    .expect("run mkfifo");
                assert!(status.success(), "mkfifo must succeed");
            }
            RecoveryArtifactReplacement::Symlink => {
                symlink(&hook_preserved, &hook_staged)
                    .expect("replace recovery artifact with symlink");
            }
        }
    });

    let error =
        apply_staged_writes(vec![staged]).expect_err("final-boundary replacement must fail closed");
    let report = error.chain();
    let quarantine = directory.join(CLEANUP_QUARANTINE_NAME);
    let quarantined_entries = fs::read_dir(&quarantine)
        .expect("read cleanup quarantine")
        .map(|entry| entry.expect("read quarantined entry").path())
        .collect::<Vec<_>>();

    assert!(report.contains("published target"), "{report}");
    assert!(report.contains("retained quarantine path"), "{report}");
    assert!(report.contains("rollback skipped"), "{report}");
    assert_eq!(fs::read_to_string(&target).expect("read target"), "(new)");
    assert_eq!(
        fs::read_to_string(&preserved_recovery).expect("read preserved recovery artifact"),
        "(old)"
    );
    assert_eq!(
        fs::read_to_string(&backup_path).expect("read retained backup"),
        "(old)"
    );
    assert!(!staged_path.exists());
    assert_eq!(
        quarantined_entries.len(),
        1,
        "exactly the mismatched artifact must be retained"
    );
    let quarantined = &quarantined_entries[0];
    match replacement {
        RecoveryArtifactReplacement::RegularFile => assert_eq!(
            fs::read_to_string(quarantined).expect("read quarantined regular file"),
            "third-party content"
        ),
        RecoveryArtifactReplacement::Fifo => assert_fifo(quarantined),
        RecoveryArtifactReplacement::Symlink => {
            assert!(
                fs::symlink_metadata(quarantined)
                    .expect("inspect quarantined symlink")
                    .file_type()
                    .is_symlink()
            );
            assert_eq!(
                fs::read_link(quarantined).expect("read quarantined symlink"),
                preserved_recovery
            );
        }
    }

    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn exclusive_staging_does_not_follow_an_existing_symlink() {
    use std::os::unix::fs::symlink;

    let directory = test_directory("staging-symlink");
    let victim = directory.join("victim.lisp");
    let staged = directory.join("staged.lisp");
    fs::write(&victim, "secret").expect("write victim");
    symlink(&victim, &staged).expect("create staged symlink");

    let error = open_exclusive_file(&staged).expect_err("existing symlink must be rejected");

    assert_eq!(error.kind(), ErrorKind::AlreadyExists);
    assert_eq!(fs::read_to_string(&victim).expect("read victim"), "secret");
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn exclusive_staging_is_created_with_private_permissions() {
    use std::os::unix::fs::PermissionsExt;

    let directory = test_directory("staging-permissions");
    let staged = directory.join("staged.lisp");

    let file = open_exclusive_file(&staged).expect("create staged file");
    drop(file);

    let mode = fs::metadata(&staged)
        .expect("read staged metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600);
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn staging_rejects_group_or_other_writable_parent_directory() {
    use std::os::unix::fs::PermissionsExt;

    let directory = test_directory("writable-parent");
    fs::set_permissions(&directory, fs::Permissions::from_mode(0o777))
        .expect("make parent writable");
    let target = directory.join("target.lisp");

    let error = stage_write_target(target, "(new)".to_owned())
        .err()
        .expect("writable parent must be rejected");

    assert!(
        error
            .to_string()
            .contains("refusing writable parent directory")
    );
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn apply_rejects_replaced_parent_without_touching_replacement_files() {
    let directory = test_directory("replaced-parent");
    let moved_directory = directory.with_extension("moved");
    let target = directory.join("target.lisp");
    fs::write(&target, "(old)").expect("write original target");
    let staged = stage_write_target(target.clone(), "(new)".to_owned())
        .expect("stage target before replacing parent");
    fs::rename(&directory, &moved_directory).expect("move original parent");
    fs::create_dir(&directory).expect("create replacement parent");
    fs::write(&target, "(third-party)").expect("write replacement target");

    let error = apply_staged_writes(vec![staged]).expect_err("replaced parent must be rejected");

    assert!(error.chain().contains("replaced parent directory"));
    assert_eq!(
        fs::read_to_string(&target).expect("read replacement target"),
        "(third-party)"
    );
    fs::remove_dir_all(directory).expect("remove replacement directory");
    fs::remove_dir_all(moved_directory).expect("remove original directory");
}

#[cfg(unix)]
#[test]
fn post_apply_parent_replacement_is_rejected_and_rollback_retains_recovery_through_anchor() {
    let directory = test_directory("post-apply-replaced-parent");
    let moved_directory = directory.with_extension("moved");
    let target = directory.join("target.lisp");
    fs::write(&target, "(old)").expect("write original target");
    let staged = stage_write_target(target.clone(), "(new)".to_owned())
        .expect("stage target before replacing parent");
    replace_file(
        ReplaceFileRequest {
            parent: &staged.parent,
            source_name: &staged.staged_name,
            target_name: &staged.target_name,
            source_path: &staged.staged_path,
            target_path: &staged.path,
            publication_state_uncertain: Some(&staged.publication_state_uncertain),
        },
        ReplaceTargetExpectation::Existing {
            snapshot: original_target_snapshot(&staged)
                .expect("original target snapshot")
                .expect("existing target snapshot"),
            security: staged
                .original_security
                .as_ref()
                .expect("original target security"),
        },
    )
    .expect("apply through anchored directory");
    fs::rename(&directory, &moved_directory).expect("move original parent after apply");
    fs::create_dir(&directory).expect("create replacement parent");
    fs::write(&target, "(third-party)").expect("write replacement target");

    let error = finish_applied_write(&staged).expect_err("replaced parent must be rejected");
    let mut rollback_errors = Vec::new();
    rollback_failed_target(&staged, &mut rollback_errors);

    assert!(error.to_string().contains("replaced parent directory"));
    assert_eq!(rollback_errors.len(), 1, "{rollback_errors:?}");
    let rollback_report = rollback_errors.join("; ");
    assert!(rollback_report.contains("published target"));
    assert!(rollback_report.contains("public recovery entry was not moved or removed"));
    assert!(rollback_report.contains("replaced parent directory"));
    assert_eq!(
        fs::read_to_string(moved_directory.join("target.lisp"))
            .expect("read restored anchored target"),
        "(old)"
    );
    assert_eq!(
        fs::read_to_string(moved_directory.join(&staged.backup_name))
            .expect("read retained recovery artifact"),
        "(new)"
    );
    assert_eq!(
        fs::read_to_string(&target).expect("read replacement target"),
        "(third-party)"
    );
    fs::remove_dir_all(directory).expect("remove replacement directory");
    fs::remove_dir_all(moved_directory).expect("remove original directory");
}

#[cfg(unix)]
#[test]
fn duplicate_nonexistent_write_targets_are_rejected_after_parent_normalization() {
    let directory = test_directory("duplicate-targets");
    let direct = directory.join("new.lisp");
    let aliased = directory.join(".").join("new.lisp");
    let files = [(direct, "()".to_owned()), (aliased, "()".to_owned())];

    let error = reject_duplicate_write_targets(files.iter().map(|(path, _)| path))
        .expect_err("duplicate must be rejected");

    assert!(error.to_string().contains("duplicate write target"));
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn staging_rejects_a_directory_target() {
    let directory = test_directory("directory-target");
    let target = directory.join("target.lisp");
    fs::create_dir(&target).expect("create target directory");

    let error = stage_write_target(target, "()".to_owned())
        .err()
        .expect("directory target must be rejected");

    assert!(error.to_string().contains("non-regular file"));
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn staging_rejects_a_socket_target() {
    use std::os::unix::net::UnixListener;

    let directory = test_directory("socket-target");
    let target = directory.join("target.lisp");
    let listener = UnixListener::bind(&target).expect("bind target socket");

    let error = stage_write_target(target, "()".to_owned())
        .err()
        .expect("socket target must be rejected");

    assert!(error.to_string().contains("non-regular file"));
    drop(listener);
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn staging_rejects_a_hard_linked_target() {
    let directory = test_directory("hard-linked-target");
    let target = directory.join("target.lisp");
    let alias = directory.join("alias.lisp");
    fs::write(&target, "(old)").expect("write target");
    fs::hard_link(&target, &alias).expect("create hard link");

    let error = stage_write_target(target, "(new)".to_owned())
        .err()
        .expect("hard-linked target must be rejected");

    assert!(error.to_string().contains("hard-linked target"));
    assert_eq!(fs::read_to_string(alias).expect("read alias"), "(old)");
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn staging_creates_an_independent_backup_copy() {
    let directory = test_directory("independent-backup");
    let target = directory.join("target.lisp");
    fs::write(&target, "(old)").expect("write original target");

    let staged =
        stage_write_target(target.clone(), "(new)".to_owned()).expect("stage target with backup");
    fs::write(&target, "(changed)").expect("modify original target");

    assert_eq!(
        fs::read_to_string(&staged.backup_path).expect("read independent backup"),
        "(old)"
    );
    cleanup_unapplied_write(&staged, &mut Vec::new());
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn apply_rejects_a_target_replaced_after_staging() {
    let directory = test_directory("replaced-target");
    let target = directory.join("target.lisp");
    fs::write(&target, "(old)").expect("write original target");
    let staged =
        stage_write_target(target.clone(), "(new)".to_owned()).expect("stage target with backup");
    fs::remove_file(&target).expect("remove original target");
    fs::write(&target, "(concurrent)").expect("write replacement target");

    let error = apply_staged_writes(vec![staged]).expect_err("replacement must be rejected");

    // The replacement is rejected either by filesystem-identity mismatch
    // ("replaced target") or, on filesystems that reuse the freed inode
    // number (e.g. tmpfs), by the content digest ("changed content").
    let report = error.chain();
    assert!(
        report.contains("replaced target") || report.contains("target with changed content"),
        "{report}"
    );
    assert_eq!(
        fs::read_to_string(&target).expect("read concurrent target"),
        "(concurrent)"
    );
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn apply_restores_target_replaced_after_final_validation() {
    let directory = test_directory("replacement-after-final-validation");
    let target = directory.join("target.lisp");
    let preserved = directory.join("preserved-target.lisp");
    fs::write(&target, "(old)").expect("write original target");
    let staged = stage_write_target(target.clone(), "(new)".to_owned()).expect("stage target");

    let hook_target = target.clone();
    let hook_preserved = preserved.clone();
    let _guard = install_before_existing_target_replace_hook(target.clone(), move || {
        fs::rename(&hook_target, &hook_preserved).expect("preserve validated target");
        fs::write(&hook_target, "(concurrent)").expect("publish concurrent target");
    });

    let error = apply_staged_writes(vec![staged])
        .expect_err("concurrent replacement after final validation must be rejected");

    assert!(
        error
            .chain()
            .contains("target changed during atomic publication"),
        "{error:#}"
    );
    assert_eq!(
        fs::read_to_string(&target).expect("read concurrent target"),
        "(concurrent)"
    );
    assert_eq!(
        fs::read_to_string(&preserved).expect("read preserved original target"),
        "(old)"
    );
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn apply_preserves_state_when_exchange_restoration_fails() {
    let directory = test_directory("exchange-restoration-failure");
    let target = directory.join("target.lisp");
    let preserved_original = directory.join("preserved-original.lisp");
    let preserved_concurrent = directory.join("preserved-concurrent.lisp");
    fs::write(&target, "(old)").expect("write original target");
    let staged = stage_write_target(target.clone(), "(new)".to_owned()).expect("stage target");
    let staged_path = staged.staged_path.clone();
    let backup_path = staged.backup_path.clone();

    let hook_target = target.clone();
    let hook_preserved_original = preserved_original.clone();
    let _replace_guard = install_before_existing_target_replace_hook(target.clone(), move || {
        fs::rename(&hook_target, &hook_preserved_original).expect("preserve validated target");
        fs::write(&hook_target, "(concurrent)").expect("publish concurrent target");
    });
    let hook_staged_path = staged_path.clone();
    let hook_preserved_concurrent = preserved_concurrent.clone();
    let _restore_guard = install_before_exchange_restore_hook(target.clone(), move || {
        fs::rename(&hook_staged_path, &hook_preserved_concurrent)
            .expect("make exchange restoration fail while preserving displaced target");
    });

    let error = apply_staged_writes(vec![staged])
        .expect_err("failed exchange restoration must fail closed");
    let report = error.chain();

    assert!(report.contains("failed to restore exchange"), "{report}");
    assert!(report.contains("rollback skipped"), "{report}");
    assert_eq!(fs::read_to_string(&target).expect("read target"), "(new)");
    assert_eq!(
        fs::read_to_string(&preserved_original).expect("read preserved original"),
        "(old)"
    );
    assert_eq!(
        fs::read_to_string(&preserved_concurrent).expect("read preserved concurrent target"),
        "(concurrent)"
    );
    assert_eq!(
        fs::read_to_string(&backup_path).expect("read retained backup"),
        "(old)"
    );
    assert!(!staged_path.exists());
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn apply_preserves_a_regular_file_replacing_the_recovery_artifact() {
    assert_changed_recovery_artifact_is_preserved(
        "post-publication-regular-recovery-replacement",
        RecoveryArtifactReplacement::RegularFile,
    );
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn apply_preserves_a_fifo_replacing_the_recovery_artifact() {
    assert_changed_recovery_artifact_is_preserved(
        "post-publication-fifo-recovery-replacement",
        RecoveryArtifactReplacement::Fifo,
    );
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn apply_preserves_a_symlink_replacing_the_recovery_artifact() {
    assert_changed_recovery_artifact_is_preserved(
        "post-publication-symlink-recovery-replacement",
        RecoveryArtifactReplacement::Symlink,
    );
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn apply_quarantines_a_regular_file_replaced_after_final_validation() {
    assert_final_validation_replacement_is_quarantined(
        "final-validation-regular-recovery-replacement",
        RecoveryArtifactReplacement::RegularFile,
    );
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn apply_quarantines_a_fifo_replaced_after_final_validation() {
    assert_final_validation_replacement_is_quarantined(
        "final-validation-fifo-recovery-replacement",
        RecoveryArtifactReplacement::Fifo,
    );
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn apply_quarantines_a_symlink_replaced_after_final_validation() {
    assert_final_validation_replacement_is_quarantined(
        "final-validation-symlink-recovery-replacement",
        RecoveryArtifactReplacement::Symlink,
    );
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn cleanup_removes_matching_artifacts_from_quarantine() {
    let directory = test_directory("cleanup-quarantine-success");
    let target = directory.join("target.lisp");
    fs::write(&target, "(old)").expect("write original target");
    let staged = stage_write_target(target.clone(), "(new)".to_owned()).expect("stage target");
    let staged_path = staged.staged_path.clone();
    let backup_path = staged.backup_path.clone();

    let mut errors = Vec::new();
    cleanup_unapplied_write(&staged, &mut errors);

    assert!(errors.is_empty(), "{errors:?}");
    assert!(!staged_path.exists());
    assert!(!backup_path.exists());
    assert_eq!(
        fs::read_dir(directory.join(CLEANUP_QUARANTINE_NAME))
            .expect("read cleanup quarantine")
            .count(),
        0,
        "successful cleanup must not retain artifact files"
    );
    assert_eq!(
        fs::read_to_string(&target).expect("read original target"),
        "(old)"
    );
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn cleanup_quarantine_move_preserves_both_entries_on_collision() {
    let directory = test_directory("cleanup-quarantine-collision");
    let source = directory.join("source.lisp");
    fs::write(&source, "(source)").expect("write source");
    let (parent, source_name) = open_anchored_parent(&source).expect("open anchored parent");
    let quarantine = open_cleanup_quarantine(&parent).expect("open cleanup quarantine");
    let collision_name = OsStr::new("collision");
    let collision_path = quarantine.display_path.join(collision_name);
    fs::write(&collision_path, "(collision)").expect("write collision");

    let error = rename_directory_entry_between_directories_no_replace(
        &parent,
        &source_name,
        &quarantine,
        collision_name,
    )
    .expect_err("quarantine collision must fail closed");

    assert_eq!(error.kind(), ErrorKind::AlreadyExists);
    assert_eq!(
        fs::read_to_string(&source).expect("read retained source"),
        "(source)"
    );
    assert_eq!(
        fs::read_to_string(&collision_path).expect("read retained collision"),
        "(collision)"
    );
    drop(quarantine);
    drop(parent);
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn cleanup_quarantine_rejects_insecure_mode() {
    use std::os::unix::fs::PermissionsExt;

    let directory = test_directory("cleanup-quarantine-mode");
    let quarantine_path = directory.join(CLEANUP_QUARANTINE_NAME);
    fs::create_dir(&quarantine_path).expect("create cleanup quarantine");
    fs::set_permissions(&quarantine_path, fs::Permissions::from_mode(0o755))
        .expect("set insecure quarantine mode");
    let (parent, _) =
        open_anchored_parent(&directory.join("target.lisp")).expect("open anchored parent");

    let error =
        open_cleanup_quarantine(&parent).expect_err("insecure quarantine mode must be rejected");

    assert_eq!(error.kind(), ErrorKind::InvalidData);
    assert_eq!(
        fs::metadata(&quarantine_path)
            .expect("inspect cleanup quarantine")
            .permissions()
            .mode()
            & 0o777,
        0o755
    );
    drop(parent);
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn cleanup_quarantine_rejects_symlink() {
    use std::os::unix::fs::symlink;

    let directory = test_directory("cleanup-quarantine-symlink");
    let redirected = directory.join("redirected");
    let quarantine_path = directory.join(CLEANUP_QUARANTINE_NAME);
    fs::create_dir(&redirected).expect("create redirected directory");
    symlink(&redirected, &quarantine_path).expect("create quarantine symlink");
    let (parent, _) =
        open_anchored_parent(&directory.join("target.lisp")).expect("open anchored parent");

    open_cleanup_quarantine(&parent).expect_err("quarantine symlink must be rejected");

    assert!(
        fs::symlink_metadata(&quarantine_path)
            .expect("inspect quarantine symlink")
            .file_type()
            .is_symlink()
    );
    assert!(redirected.is_dir());
    drop(parent);
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn cleanup_quarantine_rejects_public_identity_replacement() {
    use std::os::unix::fs::PermissionsExt;

    let directory = test_directory("cleanup-quarantine-identity");
    let quarantine_path = directory.join(CLEANUP_QUARANTINE_NAME);
    let retained_path = directory.join("retained-cleanup-quarantine");
    let (parent, _) =
        open_anchored_parent(&directory.join("target.lisp")).expect("open anchored parent");
    let quarantine = open_cleanup_quarantine(&parent).expect("open cleanup quarantine");
    fs::rename(&quarantine_path, &retained_path).expect("retain opened quarantine");
    fs::create_dir(&quarantine_path).expect("replace public quarantine");
    fs::set_permissions(
        &quarantine_path,
        fs::Permissions::from_mode(CLEANUP_QUARANTINE_MODE),
    )
    .expect("set replacement quarantine mode");

    let error = validate_cleanup_quarantine_anchor(&parent, &quarantine)
        .expect_err("quarantine identity replacement must be rejected");

    assert_eq!(error.kind(), ErrorKind::InvalidData);
    assert!(retained_path.is_dir());
    assert!(quarantine_path.is_dir());
    drop(quarantine);
    drop(parent);
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn apply_failure_restores_original_when_target_was_deleted() {
    let directory = test_directory("deleted-target-before-apply");
    let target = directory.join("target.lisp");
    fs::write(&target, "(old)").expect("write original target");
    let staged = stage_write_target(target.clone(), "(new)".to_owned()).expect("stage target");
    let staged_path = staged.staged_path.clone();
    let backup_path = staged.backup_path.clone();
    fs::remove_file(&target).expect("delete target after staging");

    let error = apply_staged_writes(vec![staged])
        .expect_err("deleted target must fail validation and roll back");
    let report = error.chain();

    assert!(!report.contains("rollback/cleanup also failed"), "{report}");
    assert_eq!(
        fs::read_to_string(&target).expect("read restored target"),
        "(old)"
    );
    assert!(!staged_path.exists());
    assert!(!backup_path.exists());
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn apply_rejects_a_staging_file_replaced_after_creation() {
    let directory = test_directory("replaced-staging");
    let target = directory.join("target.lisp");
    fs::write(&target, "(old)").expect("write original target");
    let staged =
        stage_write_target(target.clone(), "(new)".to_owned()).expect("stage target with backup");
    fs::remove_file(&staged.staged_path).expect("remove staging file");
    fs::write(&staged.staged_path, "(attacker)").expect("replace staging file");

    let error = apply_staged_writes(vec![staged]).expect_err("replacement must be rejected");

    let report = error.chain();
    assert!(
        report.contains("replaced staging file")
            || report.contains("staging file with changed content"),
        "{report}"
    );
    assert_eq!(fs::read_to_string(&target).expect("read target"), "(old)");
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn apply_rejects_a_backup_replaced_after_creation() {
    let directory = test_directory("replaced-backup");
    let target = directory.join("target.lisp");
    fs::write(&target, "(old)").expect("write original target");
    let staged =
        stage_write_target(target.clone(), "(new)".to_owned()).expect("stage target with backup");
    fs::remove_file(&staged.backup_path).expect("remove backup file");
    fs::write(&staged.backup_path, "(attacker)").expect("replace backup file");

    let error = apply_staged_writes(vec![staged]).expect_err("replacement must be rejected");

    let report = error.chain();
    assert!(
        report.contains("replaced backup") || report.contains("backup with changed content"),
        "{report}"
    );
    assert_eq!(fs::read_to_string(&target).expect("read target"), "(old)");
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn apply_rejects_target_content_changed_in_place_after_staging() {
    let directory = test_directory("changed-target-content");
    let target = directory.join("target.lisp");
    fs::write(&target, "(old)").expect("write original target");
    let staged =
        stage_write_target(target.clone(), "(new)".to_owned()).expect("stage target with backup");
    fs::write(&target, "(bad)").expect("change target in place");
    assert_eq!(
        file_identity(&fs::metadata(&target).expect("read changed target metadata"))
            .expect("read changed target identity"),
        staged.original_identity.expect("original identity")
    );

    let error = apply_staged_writes(vec![staged]).expect_err("content change must be rejected");

    assert!(error.chain().contains("target with changed content"));
    assert_eq!(fs::read_to_string(&target).expect("read target"), "(bad)");
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn apply_rejects_staging_content_changed_in_place() {
    let directory = test_directory("changed-staging-content");
    let target = directory.join("target.lisp");
    fs::write(&target, "(old)").expect("write original target");
    let staged =
        stage_write_target(target.clone(), "(new)".to_owned()).expect("stage target with backup");
    fs::write(&staged.staged_path, "(bad)").expect("change staging file in place");
    assert_eq!(
        file_identity(&fs::metadata(&staged.staged_path).expect("read staging metadata"))
            .expect("read staging identity"),
        staged.staged_identity
    );

    let error = apply_staged_writes(vec![staged]).expect_err("content change must be rejected");

    assert!(error.chain().contains("staging file with changed content"));
    assert_eq!(fs::read_to_string(&target).expect("read target"), "(old)");
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn apply_rejects_backup_content_changed_in_place() {
    let directory = test_directory("changed-backup-content");
    let target = directory.join("target.lisp");
    fs::write(&target, "(old)").expect("write original target");
    let staged =
        stage_write_target(target.clone(), "(new)".to_owned()).expect("stage target with backup");
    fs::write(&staged.backup_path, "(bad)").expect("change backup in place");
    assert_eq!(
        file_identity(&fs::metadata(&staged.backup_path).expect("read backup metadata"))
            .expect("read backup identity"),
        staged.backup_identity.expect("backup identity")
    );

    let error = apply_staged_writes(vec![staged]).expect_err("content change must be rejected");

    assert!(error.chain().contains("backup with changed content"));
    assert_eq!(fs::read_to_string(&target).expect("read target"), "(old)");
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn rollback_rejects_applied_target_content_changed_in_place() {
    let directory = test_directory("changed-applied-content");
    let target = directory.join("target.lisp");
    fs::write(&target, "(old)").expect("write original target");
    let staged =
        stage_write_target(target.clone(), "(new)".to_owned()).expect("stage target with backup");
    apply_staged_write(&staged).expect("apply staged target");
    fs::write(&target, "(bad)").expect("change applied target in place");
    assert_eq!(
        file_identity(&fs::metadata(&target).expect("read applied target metadata"))
            .expect("read applied target identity"),
        staged.staged_identity
    );

    let mut errors = Vec::new();
    rollback_applied_write(&staged, &mut errors);

    assert!(
        errors
            .join("; ")
            .contains("applied target with changed content")
    );
    assert_eq!(fs::read_to_string(&target).expect("read target"), "(bad)");
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn rollback_preserves_concurrently_replaced_new_target() {
    let directory = test_directory("replaced-new-applied-target");
    let target = directory.join("target.lisp");
    let staged = stage_write_target(target.clone(), "(new)".to_owned()).expect("stage new target");
    apply_staged_write(&staged).expect("apply staged target");
    fs::remove_file(&target).expect("remove applied target");
    fs::write(&target, "(concurrent)").expect("write concurrent replacement");

    let mut errors = Vec::new();
    rollback_applied_write(&staged, &mut errors);

    // Whether the replacement is caught as a distinct inode ("replaced") or,
    // on filesystems that reuse the freed inode number, as differing content
    // ("changed content"), the concurrently published file must be preserved.
    let report = errors.join("; ");
    assert!(
        report.contains("refusing replaced newly published target")
            || report.contains("newly published target with changed content"),
        "{report}"
    );
    assert_eq!(
        fs::read_to_string(&target).expect("read concurrent target"),
        "(concurrent)"
    );
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn rollback_preserves_concurrently_modified_new_target() {
    let directory = test_directory("modified-new-applied-target");
    let target = directory.join("target.lisp");
    let staged = stage_write_target(target.clone(), "(new)".to_owned()).expect("stage new target");
    apply_staged_write(&staged).expect("apply staged target");
    fs::write(&target, "(concurrent)").expect("modify applied target");
    assert_eq!(
        file_identity(&fs::metadata(&target).expect("read modified target metadata"))
            .expect("read modified target identity"),
        staged.staged_identity
    );

    let mut errors = Vec::new();
    rollback_applied_write(&staged, &mut errors);

    assert!(
        errors
            .join("; ")
            .contains("newly published target with changed content")
    );
    assert_eq!(
        fs::read_to_string(&target).expect("read concurrent target"),
        "(concurrent)"
    );
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn rollback_preserves_deleted_new_target_pathname() {
    let directory = test_directory("deleted-new-applied-target");
    let target = directory.join("target.lisp");
    let staged = stage_write_target(target.clone(), "(new)".to_owned()).expect("stage new target");
    apply_staged_write(&staged).expect("apply staged target");
    fs::remove_file(&target).expect("remove applied target");

    let mut errors = Vec::new();
    rollback_applied_write(&staged, &mut errors);

    assert!(errors.is_empty(), "{errors:?}");
    assert!(!target.exists(), "rollback must not recreate the pathname");
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn rollback_preserves_non_regular_new_target_pathname() {
    let directory = test_directory("non-regular-new-applied-target");
    let target = directory.join("target.lisp");
    let staged = stage_write_target(target.clone(), "(new)".to_owned()).expect("stage new target");
    apply_staged_write(&staged).expect("apply staged target");
    fs::remove_file(&target).expect("remove applied target");
    fs::create_dir(&target).expect("replace applied target with directory");

    let mut errors = Vec::new();
    rollback_applied_write(&staged, &mut errors);
    let report = errors.join("; ");

    assert!(report.contains("refusing replaced newly published target"));
    assert!(report.contains(&target.display().to_string()));
    assert!(target.is_dir(), "rollback must not modify the pathname");
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn rollback_rejects_backup_content_changed_in_place() {
    let directory = test_directory("changed-rollback-backup");
    let target = directory.join("target.lisp");
    fs::write(&target, "(old)").expect("write original target");
    let staged =
        stage_write_target(target.clone(), "(new)".to_owned()).expect("stage target with backup");
    apply_staged_write(&staged).expect("apply staged target");
    fs::write(&staged.backup_path, "(bad)").expect("change backup in place");

    let mut errors = Vec::new();
    rollback_applied_write(&staged, &mut errors);

    assert!(errors.join("; ").contains("backup with changed content"));
    assert_eq!(fs::read_to_string(&target).expect("read target"), "(new)");
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(target_os = "macos")]
#[test]
fn committed_write_preserves_macos_acl() {
    use std::process::Command;

    let directory = test_directory("preserve-macos-acl");
    let target = directory.join("target.lisp");
    fs::write(&target, "(old)").expect("write original target");
    let status = Command::new("/bin/chmod")
        .args(["+a", "everyone deny execute"])
        .arg(&target)
        .status()
        .expect("run chmod");
    assert!(status.success(), "set target ACL");
    let original_acl = crate::shared::macos_acl::read_acl(
        &open_existing_file(&target).expect("open original target"),
    )
    .expect("read original ACL")
    .expect("target ACL");

    let staged =
        stage_write_target(target.clone(), "(new)".to_owned()).expect("stage target with ACL");
    for path in [&staged.staged_path, &staged.backup_path] {
        let acl = crate::shared::macos_acl::read_acl(
            &open_existing_file(path).expect("open transaction file"),
        )
        .expect("read transaction ACL")
        .expect("transaction ACL");
        assert_eq!(acl, original_acl);
    }
    apply_staged_writes(vec![staged]).expect("commit write");

    let committed_acl = crate::shared::macos_acl::read_acl(
        &open_existing_file(&target).expect("open committed target"),
    )
    .expect("read committed ACL")
    .expect("committed ACL");
    assert_eq!(committed_acl, original_acl);
    assert_eq!(fs::read_to_string(&target).expect("read target"), "(new)");
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(target_os = "macos")]
#[test]
fn write_acl_removes_existing_macos_acl() {
    use std::process::Command;

    let directory = test_directory("remove-macos-acl");
    let target = directory.join("target.lisp");
    fs::write(&target, "(old)").expect("write target");
    let status = Command::new("/bin/chmod")
        .args(["+a", "everyone deny execute"])
        .arg(&target)
        .status()
        .expect("run chmod");
    assert!(status.success(), "set target ACL");
    let file = open_existing_file(&target).expect("open target");
    assert!(
        crate::shared::macos_acl::read_acl(&file)
            .expect("read original ACL")
            .is_some(),
        "target must have an ACL before removal"
    );

    crate::shared::macos_acl::write_acl(&file, None).expect("remove target ACL");

    assert_eq!(
        crate::shared::macos_acl::read_acl(&file).expect("read removed ACL"),
        None
    );
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(target_os = "macos")]
#[test]
fn apply_rejects_macos_acl_changed_after_staging() {
    use std::process::Command;

    let directory = test_directory("changed-macos-acl");
    let target = directory.join("target.lisp");
    fs::write(&target, "(old)").expect("write original target");
    let status = Command::new("/bin/chmod")
        .args(["+a", "everyone deny execute"])
        .arg(&target)
        .status()
        .expect("run chmod");
    assert!(status.success(), "set target ACL");
    let staged =
        stage_write_target(target.clone(), "(new)".to_owned()).expect("stage target with ACL");
    let status = Command::new("/bin/chmod")
        .arg("-N")
        .arg(&target)
        .status()
        .expect("run chmod");
    assert!(status.success(), "remove target ACL");

    let error = apply_staged_writes(vec![staged]).expect_err("ACL change must be rejected");

    assert!(
        error
            .chain()
            .contains("target with changed security metadata")
    );
    assert_eq!(fs::read_to_string(&target).expect("read target"), "(old)");
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn committed_write_preserves_target_permissions() {
    use std::os::unix::fs::PermissionsExt;

    let directory = test_directory("preserve-permissions");
    let target = directory.join("target.lisp");
    fs::write(&target, "(old)").expect("write original target");
    fs::set_permissions(&target, fs::Permissions::from_mode(0o640))
        .expect("set original permissions");

    write_file_with_rollback(target.clone(), "(new)".to_owned(), Dialect::CommonLisp)
        .expect("commit write");

    let mode = fs::metadata(&target)
        .expect("read target metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o640);
    assert_eq!(fs::read_to_string(&target).expect("read target"), "(new)");
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn committed_write_preserves_owner_group_and_extended_attributes() {
    use std::ffi::OsStr;
    use std::os::unix::fs::MetadataExt;
    use xattr::FileExt;

    let directory = test_directory("preserve-security-metadata");
    let target = directory.join("target.lisp");
    fs::write(&target, "(old)").expect("write original target");
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&target)
        .expect("open target");
    #[cfg(target_os = "macos")]
    let attribute = OsStr::new("com.paredit.test");
    #[cfg(not(target_os = "macos"))]
    let attribute = OsStr::new("user.paredit.test");
    // Extended-attribute preservation can only be exercised where the
    // filesystem supports xattrs. Sandboxed CI tmpfs and some backends
    // reject `setxattr` with ENOTSUP; skip rather than fail there.
    match file.set_xattr(attribute, b"security-value") {
        Ok(()) => {}
        Err(error) if is_xattr_unsupported(&error) => return,
        Err(error) => panic!("set extended attribute: {error}"),
    }
    let before = file.metadata().expect("read metadata");
    drop(file);

    write_file_with_rollback(target.clone(), "(new)".to_owned(), Dialect::CommonLisp)
        .expect("commit write");

    let file = fs::File::open(&target).expect("open committed target");
    let after = file.metadata().expect("read committed metadata");
    assert_eq!((after.uid(), after.gid()), (before.uid(), before.gid()));
    assert_eq!(
        file.get_xattr(attribute).expect("get extended attribute"),
        Some(b"security-value".to_vec())
    );
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn apply_rejects_security_metadata_changed_after_staging() {
    use std::os::unix::fs::PermissionsExt;

    let directory = test_directory("changed-security-metadata");
    let target = directory.join("target.lisp");
    fs::write(&target, "(old)").expect("write original target");
    let staged =
        stage_write_target(target.clone(), "(new)".to_owned()).expect("stage target with backup");
    fs::set_permissions(&target, fs::Permissions::from_mode(0o600))
        .expect("change target permissions");

    let error = apply_staged_writes(vec![staged]).expect_err("metadata change must be rejected");

    assert!(error.chain().contains("changed security metadata"));
    assert_eq!(fs::read_to_string(&target).expect("read target"), "(old)");
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn replaced_backup_is_rejected_before_commit_and_cleanup_failure_is_reported() {
    let directory = test_directory("committed-cleanup-error");
    let target = directory.join("target.lisp");
    fs::write(&target, "(old)").expect("write original target");
    let staged =
        stage_write_target(target.clone(), "(new)".to_owned()).expect("stage target with backup");
    fs::remove_file(&staged.backup_path).expect("remove backup file");
    fs::create_dir(&staged.backup_path).expect("block backup cleanup");
    let backup_path = staged.backup_path.display().to_string();

    let error = apply_staged_writes(vec![staged]).expect_err("replacement must be rejected");
    let report = error.chain();

    assert!(report.contains("replaced backup"));
    assert!(report.contains(&backup_path));
    assert_eq!(fs::read_to_string(&target).expect("read target"), "(old)");
    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn apply_failure_restores_applied_targets_and_cleans_unvisited_staging() {
    let directory = test_directory("apply-failure-cleanup");
    let paths = ["first.lisp", "second.lisp", "third.lisp"].map(|name| directory.join(name));
    for path in &paths {
        fs::write(path, "(old)").expect("write original target");
    }

    let staged = paths
        .iter()
        .cloned()
        .map(|path| stage_write_target(path, "(new)".to_owned()).expect("stage target"))
        .collect::<Vec<_>>();
    fs::remove_file(&staged[1].staged_path).expect("force second apply to fail");

    let error = apply_staged_writes(staged).expect_err("second apply must fail");

    assert!(error.chain().contains("failed to write"));
    for path in &paths {
        assert_eq!(
            fs::read_to_string(path).expect("read restored target"),
            "(old)"
        );
    }
    let mut artifacts = fs::read_dir(&directory)
        .expect("read test directory")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains(".paredit-"))
        .collect::<Vec<_>>();
    artifacts.sort();
    assert_eq!(
        artifacts,
        [
            ".first.lisp.paredit-lock",
            ".second.lisp.paredit-lock",
            ".third.lisp.paredit-lock"
        ]
    );

    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn apply_failure_rolls_back_a_newly_created_target() {
    let directory = test_directory("apply-failure-new-target");
    let new_path = directory.join("new.lisp");
    let failed_path = directory.join("failed.lisp");
    fs::write(&failed_path, "(old)").expect("write failed target");
    let staged = vec![
        stage_write_target(new_path.clone(), "(new)".to_owned()).expect("stage new target"),
        stage_write_target(failed_path.clone(), "(new)".to_owned()).expect("stage failed target"),
    ];
    fs::remove_file(&staged[1].staged_path).expect("force second apply to fail");

    let error = apply_staged_writes(staged).expect_err("second apply must fail");
    let report = error.chain();

    assert!(report.contains(&format!("failed to write {}", failed_path.display())));
    assert!(!report.contains("rollback/cleanup also failed"));
    assert!(!new_path.exists());
    assert_eq!(
        fs::read_to_string(&failed_path).expect("read failed target"),
        "(old)"
    );

    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn apply_failure_preserves_apply_error_and_aggregates_cleanup_errors() {
    let directory = test_directory("apply-failure-errors");
    let failed_path = directory.join("failed.lisp");
    let unvisited_path = directory.join("unvisited.lisp");
    fs::write(&failed_path, "(old)").expect("write failed target");
    fs::write(&unvisited_path, "(old)").expect("write unvisited target");

    let staged = vec![
        stage_write_target(failed_path.clone(), "(new)".to_owned()).expect("stage failed target"),
        stage_write_target(unvisited_path, "(new)".to_owned()).expect("stage unvisited target"),
    ];
    fs::remove_file(&staged[0].staged_path).expect("force first apply to fail");
    fs::remove_file(&staged[1].staged_path).expect("remove unvisited staging file");
    fs::create_dir(&staged[1].staged_path).expect("block staging cleanup");
    fs::remove_file(&staged[1].backup_path).expect("remove unvisited backup");
    fs::create_dir(&staged[1].backup_path).expect("block backup cleanup");
    let staged_path = staged[1].staged_path.display().to_string();
    let backup_path = staged[1].backup_path.display().to_string();

    let error = apply_staged_writes(staged).expect_err("first apply must fail");
    let report = error.chain();

    assert!(report.contains(&format!("failed to write {}", failed_path.display())));
    assert!(report.contains(&staged_path));
    assert!(report.contains(&backup_path));

    fs::remove_dir_all(directory).expect("remove test directory");
}

#[cfg(unix)]
#[test]
fn cleanup_preserves_replaced_regular_staging_file() {
    let directory = test_directory("cleanup-replaced-staging-file");
    let failed_path = directory.join("failed.lisp");
    let unvisited_path = directory.join("unvisited.lisp");
    fs::write(&failed_path, "(old)").expect("write failed target");
    fs::write(&unvisited_path, "(old)").expect("write unvisited target");

    let staged = vec![
        stage_write_target(failed_path, "(new)".to_owned()).expect("stage failed target"),
        stage_write_target(unvisited_path, "(new)".to_owned()).expect("stage unvisited target"),
    ];
    fs::remove_file(&staged[0].staged_path).expect("force first apply to fail");
    fs::remove_file(&staged[1].staged_path).expect("remove unvisited staging file");
    fs::write(&staged[1].staged_path, "third-party content")
        .expect("replace unvisited staging file");
    let replaced_path = staged[1].staged_path.clone();

    let error = apply_staged_writes(staged).expect_err("first apply must fail");
    let report = error.chain();

    assert!(
        report.contains("refusing replaced staging file")
            || report.contains("staging file with changed content"),
        "{report}"
    );
    assert_eq!(
        fs::read_to_string(&replaced_path).expect("read preserved replacement"),
        "third-party content"
    );

    fs::remove_dir_all(directory).expect("remove test directory");
}
