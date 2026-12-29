// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The advisory locks a process holds on the catalog database for as long
//! as it runs, in place of the data directory's lock files: a server, a
//! command that runs beside a server, and a command that runs alone. The
//! live tests need a PostgreSQL server.

use super::super::schema::{COMMANDS_LOCK, Holds, SERVERS_LOCK, lock_refusal, lock_text};
use crate::datadir::Sharing;

// What must work.

#[test]
fn a_server_shares_the_servers_lock_with_the_other_servers() {
    assert_eq!(
        lock_text(Holds::Serve),
        format!("SELECT pg_try_advisory_lock_shared({SERVERS_LOCK}), true"),
        "several servers serve one database"
    );
}

#[test]
fn a_command_beside_a_server_shares_the_commands_lock() {
    assert_eq!(
        lock_text(Holds::Beside),
        format!("SELECT true, pg_try_advisory_lock_shared({COMMANDS_LOCK})"),
        "with other such commands, and takes nothing a server holds"
    );
}

#[test]
fn a_command_alone_tries_both_locks_and_shares_neither() {
    assert_eq!(
        lock_text(Holds::Alone),
        format!(
            "SELECT pg_try_advisory_lock({SERVERS_LOCK}), pg_try_advisory_lock({COMMANDS_LOCK})"
        ),
        "no server and no other command"
    );
}

#[test]
fn locks_that_were_given_are_no_refusal() {
    for holds in [Holds::Serve, Holds::Beside, Holds::Alone] {
        assert_eq!(lock_refusal(holds, true, true), None, "{holds:?}");
    }
}

#[test]
fn the_kind_of_work_on_the_data_directory_is_the_kind_on_the_database() {
    assert_eq!(Holds::from(Sharing::Serve), Holds::Serve, "a server");
    assert_eq!(Holds::from(Sharing::Beside), Holds::Beside, "beside one");
    assert_eq!(Holds::from(Sharing::Alone), Holds::Alone, "alone");
}

// What must be refused.

#[test]
fn a_server_is_told_what_may_hold_the_database() {
    let why = lock_refusal(Holds::Serve, false, true).expect("refused");
    assert_eq!(
        why,
        "a command that runs alone, a migration, or a server of release 0.4.17 or earlier \
         holds this database's lock for itself; start this server when that command has \
         ended, or stop the earlier release's server: every server of one database runs the \
         same release",
        "who it may be, and what to do"
    );
}

#[test]
fn a_command_beside_a_server_is_told_to_wait_for_the_one_that_runs_alone() {
    let why = lock_refusal(Holds::Beside, true, false).expect("refused");
    assert_eq!(
        why,
        "a command that runs alone, or a migration, holds this database's lock; run this \
         command again when it has ended",
        "who it may be, and what to do"
    );
}

#[test]
fn a_command_alone_is_told_to_stop_the_servers_and_wait_for_the_commands() {
    for (servers, commands) in [(false, true), (true, false), (false, false)] {
        let why = lock_refusal(Holds::Alone, servers, commands).expect("refused");
        assert_eq!(
            why,
            "a server or another command holds this database's locks; this command runs \
             alone: stop every server, wait for the other commands to end, and run it again",
            "servers {servers}, commands {commands}"
        );
    }
}

// The edges.

#[test]
fn no_lock_is_waited_for() {
    for holds in [Holds::Serve, Holds::Beside, Holds::Alone] {
        let text = lock_text(holds);
        assert_eq!(
            text.matches("pg_try_advisory_lock").count(),
            text.matches("advisory").count(),
            "{holds:?} tries, and is refused at once: {text}"
        );
    }
}

#[test]
fn a_lock_that_was_not_asked_for_is_not_a_refusal() {
    // The statement answers `true` in the column of a lock it does not
    // take; a `false` there cannot come from the server.
    assert_eq!(
        lock_refusal(Holds::Serve, true, false),
        None,
        "a server takes nothing on the commands' lock"
    );
    assert_eq!(
        lock_refusal(Holds::Beside, false, true),
        None,
        "a command beside a server takes nothing on the servers' lock"
    );
}

#[cfg(feature = "backend-tests")]
mod on_a_server {
    use crate::backend::postgres::tests::live::wait;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    use super::super::super::catalog::Database;
    use super::super::super::schema::{
        COMMANDS_LOCK, Holds, MIGRATIONS, SERVERS_LOCK, take_locks_for,
    };
    use super::super::live::value;
    use super::super::schema_tests::live::Db;
    use crate::config::StorageError;
    use crate::store::StoreError;

    /// A server of release 0.4.15 to 0.4.17 on `db`, as far as the lock
    /// goes: a session that holds the servers' lock for itself, as such a
    /// server takes it. It holds it while the runtime and the client are
    /// kept.
    fn earlier_server(db: &Db) -> (tokio::runtime::Runtime, tokio_postgres::Client) {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("a runtime");
        let client = runtime.block_on(db.admin());
        runtime
            .block_on(client.batch_execute(&format!("SELECT pg_advisory_lock({SERVERS_LOCK})")))
            .expect("the earlier release's server holds the lock for itself");
        (runtime, client)
    }

    /// A migrated database of the test's own.
    fn migrated() -> Db {
        wait(Db::migrated())
    }

    /// Connects to `db` as the application role for the work `holds`.
    fn connect(db: &Db, holds: Holds) -> Result<Arc<Database>, String> {
        let (_dir, settings) = db.settings("vcon_app");
        Database::connect_as(&settings, holds).map_err(|StorageError(why)| why)
    }

    /// The advisory locks held in the database, as `key:mode` in order.
    fn held(db: &Db) -> String {
        wait(async {
            value(
                &db.admin().await,
                "SELECT coalesce(string_agg(((l.classid::bigint << 32) | l.objid::bigint) \
                 || ':' || l.mode, ',' ORDER BY l.objid DESC, l.mode), '') \
                 FROM pg_locks l WHERE l.locktype = 'advisory' AND l.granted AND l.database = \
                 (SELECT oid FROM pg_database WHERE datname = current_database())",
            )
            .await
        })
    }

    const SERVER_REFUSED: &str = "catalog.postgres: a command that runs alone, a migration, or \
                                  a server of release 0.4.17 or earlier holds this database's \
                                  lock for itself";
    const BESIDE_REFUSED: &str =
        "catalog.postgres: a command that runs alone, or a migration, holds this database's lock";
    const ALONE_REFUSED: &str =
        "catalog.postgres: a server or another command holds this database's locks";

    // What must work.

    #[test]
    fn a_command_runs_beside_a_server() {
        let db = migrated();
        let _server = connect(&db, Holds::Serve).expect("the server");
        let _command = connect(&db, Holds::Beside).expect("a command beside it");
        assert_eq!(
            held(&db),
            format!("{SERVERS_LOCK}:ShareLock,{COMMANDS_LOCK}:ShareLock"),
            "each holds its own lock"
        );
    }

    #[test]
    fn two_servers_serve_one_database_and_share_the_servers_lock() {
        let db = migrated();
        let _one = connect(&db, Holds::Serve).expect("one server");
        let _two = connect(&db, Holds::Serve).expect("a second server");
        assert_eq!(
            held(&db),
            format!("{SERVERS_LOCK}:ShareLock,{SERVERS_LOCK}:ShareLock"),
            "both hold the servers' lock, shared"
        );
    }

    #[test]
    fn a_command_beside_runs_while_three_servers_serve() {
        let db = migrated();
        let _servers: Vec<_> = (0..3)
            .map(|_| connect(&db, Holds::Serve).expect("a server"))
            .collect();
        connect(&db, Holds::Beside).expect("a command beside them");
    }

    #[test]
    fn a_server_starts_while_a_command_runs_beside() {
        let db = migrated();
        let _command = connect(&db, Holds::Beside).expect("a command");
        connect(&db, Holds::Serve).expect("the server starts");
    }

    #[test]
    fn two_commands_run_beside_each_other() {
        let db = migrated();
        let _one = connect(&db, Holds::Beside).expect("one");
        let _two = connect(&db, Holds::Beside).expect("another");
    }

    #[test]
    fn a_command_runs_alone_when_nothing_else_does_and_holds_both_locks() {
        let db = migrated();
        let _command = connect(&db, Holds::Alone).expect("alone");
        assert_eq!(
            held(&db),
            format!("{SERVERS_LOCK}:ExclusiveLock,{COMMANDS_LOCK}:ExclusiveLock"),
            "the servers' lock and the commands' lock"
        );
    }

    #[test]
    fn a_command_alone_runs_once_the_server_has_stopped() {
        let db = migrated();
        let server = connect(&db, Holds::Serve).expect("the server");
        server.give_up_lock();
        connect(&db, Holds::Alone).expect("alone, after the server");
    }

    #[test]
    fn a_server_starts_once_the_command_alone_has_ended() {
        let db = migrated();
        let command = connect(&db, Holds::Alone).expect("alone");
        command.give_up_lock();
        assert_eq!(held(&db), "", "both locks are given up");
        connect(&db, Holds::Serve).expect("the server, after the command");
    }

    /// Ends every session that holds an advisory lock, as a restart of the
    /// database ends them.
    fn end_the_locks(db: &Db) {
        let ended = wait(async {
            value(
                &db.admin().await,
                "SELECT count(pg_terminate_backend(l.pid, 10000)) FROM pg_locks l \
                 JOIN pg_database d ON d.oid = l.database \
                 WHERE d.datname = current_database() AND l.locktype = 'advisory'",
            )
            .await
        });
        assert_ne!(ended, "0", "a lock was held");
    }

    /// Waits until `database` has noticed the loss of its lock.
    fn noticed(database: &Database) {
        let deadline = Instant::now() + crate::live_deadline::LIVE_DEADLINE;
        while database.lock_losses() == 0 {
            assert!(Instant::now() < deadline, "the loss is noticed");
            database.keep_lock();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Waits until `database` may work again.
    fn held_again(database: &Database) {
        let deadline = Instant::now() + crate::live_deadline::LIVE_DEADLINE;
        while !database.keep_lock() {
            assert!(Instant::now() < deadline, "the lock is taken again");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_server_whose_lock_s_session_ended_takes_the_lock_again() {
        let db = migrated();
        let server = connect(&db, Holds::Serve).expect("the server");
        // Two: the lock's new connection could take the place of one of them.
        let before = [(); 2].map(|()| server.lease().expect("made before the loss"));
        drop(before);
        assert_eq!(server.idle(), 2, "and kept");
        end_the_locks(&db);
        noticed(&server);
        held_again(&server);
        assert_eq!(held(&db), format!("{SERVERS_LOCK}:ShareLock"), "as before");
        assert_eq!(server.idle(), 0, "no connection made before it is used");
        assert_eq!(server.lock_losses(), 1, "one loss");
        assert!(server.lease().is_ok(), "the server works on");
        let why = connect(&db, Holds::Alone).expect_err("refused");
        assert!(why.starts_with(ALONE_REFUSED), "no command alone: {why}");
    }

    #[test]
    fn a_connection_in_use_when_the_lock_was_lost_is_not_used_again() {
        let db = migrated();
        let server = connect(&db, Holds::Serve).expect("the server");
        let in_use = server.lease().expect("a connection");
        end_the_locks(&db);
        noticed(&server);
        held_again(&server);
        drop(in_use);
        assert_eq!(server.idle(), 0, "it did not go back to the pool");
    }

    /// It asked while the server had its lock, and its place came after.
    #[test]
    fn one_that_waited_for_a_place_when_the_lock_was_lost_gets_no_connection() {
        let db = migrated();
        let (_dir, mut settings) = db.settings("vcon_app");
        settings.pool = 2;
        let server = Database::connect_as(&settings, Holds::Serve).expect("the server");
        let in_use = server.lease().expect("the one place beside the lock's");
        let waiting = {
            let server = server.clone();
            std::thread::spawn(move || server.lease().err())
        };
        // Long enough to stand in the line for the place.
        std::thread::sleep(Duration::from_millis(300));
        end_the_locks(&db);
        noticed(&server);
        held_again(&server);
        drop(in_use);
        assert_eq!(
            waiting.join().expect("ends"),
            Some(StoreError::Io),
            "it asked with the lock that is gone"
        );
        assert!(server.lease().is_ok(), "one that asks now has it");
    }

    #[test]
    fn a_server_that_lost_its_lock_does_nothing_while_a_command_runs_alone() {
        let db = migrated();
        let server = connect(&db, Holds::Serve).expect("the server");
        end_the_locks(&db);
        let command = connect(&db, Holds::Alone).expect("no server holds a lock");
        noticed(&server);
        assert!(!server.keep_lock(), "the command has the database");
        assert_eq!(
            server.lease().err(),
            Some(StoreError::Io),
            "no connection is handed out"
        );
        let request = crate::holds::waiting_until(Instant::now(), || server.lease().err());
        assert_eq!(
            request,
            Some(StoreError::Busy),
            "a request that changed nothing is told to come again"
        );
        command.give_up_lock();
        held_again(&server);
        assert!(
            server.lease().is_ok(),
            "it serves again once that has ended"
        );
        assert_eq!(server.lock_losses(), 1, "all of it was one loss");
    }

    #[test]
    fn a_server_that_lost_its_lock_stays_out_of_a_schema_it_does_not_know() {
        let db = migrated();
        let server = connect(&db, Holds::Serve).expect("the server");
        drop(server.lease().expect("a connection made before the loss"));
        end_the_locks(&db);
        let newer: Vec<&str> = MIGRATIONS.iter().copied().chain(["SELECT 1"]).collect();
        wait(db.migrate_with(&newer)).expect("a newer release migrates");
        noticed(&server);
        std::thread::sleep(Duration::from_millis(1100));
        assert!(!server.keep_lock(), "asked for again, and refused");
        assert!(server.lease().is_err(), "the kept connection is not used");
    }

    #[test]
    fn a_command_that_lost_its_lock_does_not_go_on() {
        for holds in [Holds::Beside, Holds::Alone] {
            let db = migrated();
            let command = connect(&db, holds).expect("the command");
            end_the_locks(&db);
            noticed(&command);
            std::thread::sleep(Duration::from_millis(1100));
            assert!(!command.keep_lock(), "{holds:?}");
            assert!(command.lease().is_err(), "{holds:?}: nothing is done");
            assert_eq!(held(&db), "", "{holds:?}: and no lock is taken");
        }
    }

    #[test]
    fn a_server_that_gave_its_lock_up_does_not_take_it_again() {
        let db = migrated();
        let server = connect(&db, Holds::Serve).expect("the server");
        server.give_up_lock();
        server.probe_lock();
        assert!(server.keep_lock(), "its last work goes on");
        assert_eq!(held(&db), "", "without the lock");
        assert_eq!(server.lock_losses(), 0, "nothing was lost");
    }

    /// Passes connections on to `port`, until it falls silent: then the ones
    /// it has stay open and pass nothing, as with a host that is gone without
    /// a word, and new ones are passed on as before.
    struct Between {
        port: u16,
        round: Arc<AtomicUsize>,
        /// Whether a new connection is closed at once.
        shut: Arc<AtomicBool>,
    }

    impl Between {
        fn new(to: u16) -> Between {
            let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
            let port = listener.local_addr().expect("its address").port();
            let shut = Arc::new(AtomicBool::new(false));
            let refuses = shut.clone();
            let round = Arc::new(AtomicUsize::new(0));
            let now = round.clone();
            // thread-detached: it accepts for as long as the test's process runs
            std::thread::spawn(move || {
                for client in listener.incoming() {
                    let client = client.expect("a connection");
                    if refuses.load(Ordering::SeqCst) {
                        continue;
                    }
                    let server = TcpStream::connect(("localhost", to)).expect("the database");
                    let made = now.load(Ordering::SeqCst);
                    for (mut from, mut to) in [
                        (
                            client.try_clone().expect("a clone"),
                            server.try_clone().expect("a clone"),
                        ),
                        (server, client),
                    ] {
                        let now = now.clone();
                        // thread-detached: a silent connection never ends
                        std::thread::spawn(move || {
                            let mut bytes = [0; 16384];
                            while let Ok(read @ 1..) = from.read(&mut bytes) {
                                while now.load(Ordering::SeqCst) != made {
                                    std::thread::park();
                                }
                                if to.write_all(&bytes[..read]).is_err() {
                                    break;
                                }
                            }
                            let _ = to.shutdown(std::net::Shutdown::Both);
                        });
                    }
                }
            });
            Between { port, round, shut }
        }

        fn fall_silent(&self) {
            self.round.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// A database that takes no new connection may only be slow: what is under
    /// way is not cut for it.
    #[test]
    fn a_statement_under_way_goes_on_while_no_new_connection_can_be_made() {
        let db = migrated();
        let (_dir, mut settings) = db.settings("vcon_app");
        let between = Between::new(settings.port);
        settings.port = between.port;
        let server = Database::connect_as(&settings, Holds::Serve).expect("the server");
        let lease = server.lease().expect("a connection");
        between.shut.store(true, Ordering::SeqCst);
        let working = std::thread::spawn(move || {
            wait(lease.client().batch_execute("SELECT pg_sleep(3)")).is_ok()
        });
        std::thread::sleep(Duration::from_millis(300));
        end_the_locks(&db);
        noticed(&server);
        assert!(!server.keep_lock(), "it cannot ask for its lock");
        assert!(
            working.join().expect("ends"),
            "the statement had its answer"
        );
        between.shut.store(false, Ordering::SeqCst);
        held_again(&server);
    }

    /// The database is gone without a word while a statement waits for its
    /// answer, and a request for its place. The lock's connection gives its
    /// own place back, and the request must not have that before the new one.
    #[test]
    fn a_statement_with_no_answer_ends_when_the_lock_is_taken_again() {
        let db = migrated();
        let (_dir, mut settings) = db.settings("vcon_app");
        let between = Between::new(settings.port);
        settings.port = between.port;
        settings.pool = 2;
        let server = Database::connect_as(&settings, Holds::Serve).expect("the server");
        let lease = server.lease().expect("the one place beside the lock's");
        let next = {
            let server = server.clone();
            std::thread::spawn(move || server.lease().err())
        };
        // Long enough to stand in the line for the place.
        std::thread::sleep(Duration::from_millis(300));
        between.fall_silent();
        let waiting = std::thread::spawn(move || {
            let answer = wait(lease.client().batch_execute("SELECT 1"));
            drop(lease);
            answer.is_err()
        });
        let asked = Instant::now();
        server.probe_lock();
        held_again(&server);
        assert!(server.lease().is_ok(), "the place is free again");
        assert!(
            asked.elapsed() < Duration::from_secs(20),
            "in the time that an answer may take: {:?}",
            asked.elapsed()
        );
        assert!(waiting.join().expect("ends"), "the statement failed");
        assert_eq!(
            next.join().expect("ends"),
            Some(StoreError::Io),
            "it asked with the lock that is gone"
        );
    }

    #[test]
    fn a_lock_s_connection_that_no_longer_answers_is_noticed_when_it_is_asked() {
        let db = migrated();
        let (_dir, mut settings) = db.settings("vcon_app");
        let between = Between::new(settings.port);
        settings.port = between.port;
        let server = Database::connect_as(&settings, Holds::Serve).expect("the server");
        server.probe_lock();
        assert_eq!(server.lock_losses(), 0, "it answers");
        between.fall_silent();
        assert!(server.keep_lock(), "nothing says that it is gone");
        let asked = Instant::now();
        server.probe_lock();
        assert_eq!(server.lock_losses(), 1, "the silence is noticed");
        assert!(
            asked.elapsed() < Duration::from_secs(15),
            "after the time an answer may take: {:?}",
            asked.elapsed()
        );
        held_again(&server);
        assert!(server.lease().is_ok(), "over a new connection");
    }

    // What must be refused.

    #[test]
    fn a_command_alone_is_refused_while_a_server_runs() {
        let db = migrated();
        let _server = connect(&db, Holds::Serve).expect("the server");
        let why = connect(&db, Holds::Alone).expect_err("refused");
        assert!(why.starts_with(ALONE_REFUSED), "says who holds it: {why}");
    }

    #[test]
    fn a_command_alone_is_refused_while_the_second_of_two_servers_runs() {
        let db = migrated();
        let first = connect(&db, Holds::Serve).expect("the first");
        let _second = connect(&db, Holds::Serve).expect("the second");
        first.give_up_lock();
        let why = connect(&db, Holds::Alone).expect_err("refused");
        assert!(
            why.starts_with(ALONE_REFUSED),
            "one server still runs: {why}"
        );
    }

    /// A server of 0.4.15 to 0.4.17 tries the servers' lock for itself:
    /// `pg_try_advisory_lock`, held here by a session of the test's own.
    #[test]
    fn a_server_is_refused_while_a_server_of_an_earlier_release_holds_the_database_alone() {
        let db = migrated();
        let _earlier = earlier_server(&db);
        let why = connect(&db, Holds::Serve).expect_err("refused");
        assert!(why.starts_with(SERVER_REFUSED), "names it: {why}");
        assert!(
            why.contains("server of release 0.4.17 or earlier")
                && why.contains("every server of one database runs the same release"),
            "says what to do: {why}"
        );
        assert_eq!(
            held(&db),
            format!("{SERVERS_LOCK}:ExclusiveLock"),
            "the refused server holds nothing"
        );
    }

    /// What the earlier release's server tries, `pg_try_advisory_lock`, is
    /// refused while a server of this release holds the lock shared.
    #[test]
    fn a_server_of_an_earlier_release_cannot_take_a_database_this_release_serves() {
        let db = migrated();
        let _server = connect(&db, Holds::Serve).expect("this release's server");
        let tried = wait(async {
            value(
                &db.admin().await,
                &format!("SELECT pg_try_advisory_lock({SERVERS_LOCK})"),
            )
            .await
        });
        assert_eq!(tried, "f", "the earlier release's try is refused");
    }

    /// The order an operator meets: an earlier release serves a database
    /// at its own schema version, 14. A server of this release is refused
    /// by the version first, and `migrate` by the earlier server's lock.
    #[test]
    fn a_new_server_against_a_database_an_earlier_release_serves_is_told_to_migrate_and_migrate_to_stop_it()
     {
        let db = wait(async {
            let db = Db::fresh().await;
            db.migrate_with(&MIGRATIONS[..14])
                .await
                .expect("version 14");
            db
        });
        let _earlier = earlier_server(&db);
        let why = connect(&db, Holds::Serve).expect_err("refused");
        assert!(
            why.contains("version 14") && why.contains("vcon-server migrate"),
            "the version, and the command: {why}"
        );
        let refused = wait(db.migrate_with(MIGRATIONS)).expect_err("migrate is refused");
        assert!(
            refused.contains("stop every server"),
            "migrate says to stop the earlier server: {refused}"
        );
    }

    #[test]
    fn a_command_alone_is_refused_while_a_command_runs_beside() {
        let db = migrated();
        let _command = connect(&db, Holds::Beside).expect("a command");
        let why = connect(&db, Holds::Alone).expect_err("refused");
        assert!(why.starts_with(ALONE_REFUSED), "says who holds it: {why}");
    }

    #[test]
    fn a_second_command_alone_is_refused() {
        let db = migrated();
        let _command = connect(&db, Holds::Alone).expect("alone");
        let why = connect(&db, Holds::Alone).expect_err("refused");
        assert!(why.starts_with(ALONE_REFUSED), "says who holds it: {why}");
    }

    #[test]
    fn a_server_is_refused_while_a_command_runs_alone() {
        let db = migrated();
        let _command = connect(&db, Holds::Alone).expect("alone");
        let why = connect(&db, Holds::Serve).expect_err("refused");
        assert!(why.starts_with(SERVER_REFUSED), "says who holds it: {why}");
    }

    #[test]
    fn a_command_beside_is_refused_while_a_command_runs_alone() {
        let db = migrated();
        let _command = connect(&db, Holds::Alone).expect("alone");
        let why = connect(&db, Holds::Beside).expect_err("refused");
        assert!(why.starts_with(BESIDE_REFUSED), "says who holds it: {why}");
    }

    #[test]
    fn migrate_is_refused_while_a_command_runs_beside() {
        let db = migrated();
        let _command = connect(&db, Holds::Beside).expect("a command");
        let why = wait(db.migrate_with(MIGRATIONS)).expect_err("refused");
        assert!(
            why.contains("another server or command holds the database's locks"),
            "says so: {why}"
        );
    }

    #[test]
    fn a_command_beside_is_refused_while_migrate_holds_the_locks() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime");
        let db = runtime.block_on(Db::migrated());
        let _holder = runtime.block_on(async {
            let holder = db.admin().await;
            holder
                .batch_execute(&format!(
                    "SELECT pg_advisory_lock({SERVERS_LOCK}), pg_advisory_lock({COMMANDS_LOCK})"
                ))
                .await
                .expect("holds the locks migrate takes");
            holder
        });
        let why = connect(&db, Holds::Beside).expect_err("refused");
        assert!(why.starts_with(BESIDE_REFUSED), "says who holds it: {why}");
    }

    // The edges.

    #[tokio::test]
    async fn a_refused_work_gives_up_the_lock_it_got_while_its_session_is_open() {
        // A session that ends frees its locks, and that is seen some time
        // after: the refused work gives up what it got before it ends.
        let db = Db::migrated().await;
        let holder = db.admin().await;
        holder
            .batch_execute(&format!("SELECT pg_advisory_lock_shared({COMMANDS_LOCK})"))
            .await
            .expect("holds the commands' lock, as a command beside does");
        let client = db.app().await;
        let why = take_locks_for(&client, Holds::Alone)
            .await
            .expect_err("refused the commands' lock");
        assert!(why.starts_with("a server or another command"), "{why}");
        assert_eq!(
            value(
                &client,
                "SELECT count(*) FROM pg_locks WHERE locktype = 'advisory' AND granted \
                 AND pid = pg_backend_pid()"
            )
            .await,
            "0",
            "the session that was refused holds no lock, and is still open"
        );
    }

    #[test]
    fn a_command_alone_that_is_refused_one_lock_keeps_neither() {
        let db = migrated();
        let _command = connect(&db, Holds::Beside).expect("a command beside");
        connect(&db, Holds::Alone).expect_err("refused the commands' lock");
        assert_eq!(
            held(&db),
            format!("{COMMANDS_LOCK}:ShareLock"),
            "the servers' lock it was given is given up"
        );
        connect(&db, Holds::Serve).expect("so a server starts");
    }

    #[test]
    fn a_server_takes_nothing_on_the_commands_lock() {
        let db = migrated();
        let _server = connect(&db, Holds::Serve).expect("the server");
        assert_eq!(
            held(&db),
            format!("{SERVERS_LOCK}:ShareLock"),
            "the servers' lock alone, shared"
        );
    }

    #[test]
    fn a_command_beside_takes_nothing_on_the_servers_lock() {
        let db = migrated();
        let _command = connect(&db, Holds::Beside).expect("a command");
        assert_eq!(
            held(&db),
            format!("{COMMANDS_LOCK}:ShareLock"),
            "the commands' lock alone, shared"
        );
    }

    #[test]
    fn a_command_beside_that_ends_gives_its_lock_up() {
        let db = migrated();
        let command = connect(&db, Holds::Beside).expect("a command");
        command.give_up_lock();
        assert_eq!(held(&db), "", "nothing is held");
        connect(&db, Holds::Alone).expect("so a command runs alone");
    }

    #[test]
    fn a_process_that_ends_without_a_word_frees_its_locks() {
        let db = migrated();
        // Dropped with its lock held, as a process that is killed leaves
        // it: PostgreSQL frees the locks when it sees the session closed.
        drop(connect(&db, Holds::Alone).expect("alone"));
        let freed = crate::live_deadline::poll(
            crate::live_deadline::LIVE_DEADLINE,
            std::time::Duration::from_millis(50),
            || held(&db).is_empty(),
        );
        assert!(freed, "within the live-test deadline of the session's end");
        connect(&db, Holds::Alone).expect("the next command runs");
    }

    #[test]
    fn the_connection_that_serves_is_the_one_that_connect_makes() {
        let db = migrated();
        let (_dir, settings) = db.settings("vcon_app");
        let _server = Database::connect(&settings).expect("a server");
        assert_eq!(
            held(&db),
            format!("{SERVERS_LOCK}:ShareLock"),
            "connect is a server's connect"
        );
    }
}
