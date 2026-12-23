// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `vcon-server catalog move --to postgres`, run with the binary alone: a
//! deployment with its catalogs in the data directory and its objects in
//! a bucket stores, replaces, erases, holds, deletes and purges; the move
//! copies it into a database of the test's own, and a server then serves
//! it from there. The moves that stop part of the way leave the data
//! directory in charge, or are finished by the next run. It needs the
//! servers of `scripts/pg-test-server.sh` (`VCON_TEST_PG_*`) and the
//! S3-compatible service of `VCON_TEST_S3_*`.

#[cfg(all(feature = "backend-tests", feature = "postgres"))]
mod pg;

#[cfg(all(feature = "backend-tests", feature = "postgres"))]
#[path = "support/live_deadline.rs"]
#[allow(
    dead_code,
    reason = "this module is part of several test crates; each uses part of it"
)]
mod live_deadline;

#[cfg(all(feature = "backend-tests", feature = "postgres"))]
#[path = "support/joined.rs"]
mod joined;

#[cfg(all(feature = "backend-tests", feature = "postgres"))]
mod postgres {
    use std::io::BufRead;
    use std::net::SocketAddr;
    use std::path::Path;
    use std::process::{Child, Command, Output, Stdio};
    use std::time::Instant;

    use serde_json::Value;

    use super::joined::Joined;
    use super::pg;

    /// The vCons of the scenario, uuids of version 8.
    const KEPT: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc41";
    const HELD: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc42";
    const DELETED: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc43";
    const PURGED: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc44";

    fn s3_var(name: &str) -> String {
        std::env::var(name).unwrap_or_else(|_| {
            panic!("{name} is not set: these tests need a real S3-compatible service")
        })
    }

    /// curl, signing its request for S3 with the test service's keys.
    fn signed(method: &str, path: &str) -> bool {
        crate::live_deadline::curl(crate::live_deadline::LIVE_DEADLINE)
            .args(["-sS", "--fail", "-o", "/dev/null", "-X", method])
            .args(["--aws-sigv4", "aws:amz:us-east-1:s3", "--user"])
            .arg(format!(
                "{}:{}",
                s3_var("VCON_TEST_S3_ACCESS_KEY"),
                s3_var("VCON_TEST_S3_SECRET_KEY")
            ))
            .arg(format!("{}/{path}", s3_var("VCON_TEST_S3_ENDPOINT")))
            .status()
            .expect("runs curl")
            .success()
    }

    fn chmod_600(path: &Path) {
        std::fs::set_permissions(
            path,
            <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o600),
        )
        .expect("chmod 0600");
    }

    fn body(uuid: &str, subject: &str) -> String {
        format!(
            r#"{{"vcon": "0.4.0", "uuid": "{uuid}", "created_at": "2026-10-25T12:00:00Z", "subject": "{subject}", "parties": [{{"name": "Alice Example", "tel": "+15555550101"}}, {{"name": "Bob Example", "tel": "+15555550102"}}]}}"#
        )
    }

    /// A deployment in a data directory and a bucket of the test's own,
    /// and a database of its own to move it into. `local.toml` serves the
    /// data directory; `vcon-server.toml` and `vcon-migrate.toml` name the
    /// database, as the application's role and as the migrating one.
    struct World {
        dir: tempfile::TempDir,
        db: pg::Db,
        bucket: String,
        pem: String,
    }

    impl World {
        fn new() -> World {
            let dir = tempfile::tempdir().expect("temp dir");
            std::fs::create_dir(dir.path().join("data")).expect("data dir");
            std::fs::write(dir.path().join("master.key"), [0x6d; 32]).expect("a master key");
            chmod_600(&dir.path().join("master.key"));
            let made = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()])
                .expect("a certificate");
            std::fs::write(dir.path().join("cert.pem"), made.cert.pem()).expect("write");
            std::fs::write(dir.path().join("key.pem"), made.signing_key.serialize_pem())
                .expect("write");
            chmod_600(&dir.path().join("key.pem"));
            std::fs::copy(pg::dir().join("password"), dir.path().join("pg.password"))
                .expect("copies the password");
            chmod_600(&dir.path().join("pg.password"));
            let suffix = &uuid::Uuid::new_v4().simple().to_string()[..12];
            let bucket = format!("vcon-move-{suffix}");
            assert!(signed("PUT", &bucket), "the bucket is made");
            let w = World {
                dir,
                db: pg::Db::fresh(),
                bucket,
                pem: made.cert.pem(),
            };
            w.configure(None, "local.toml");
            w.configure(Some("vcon_app"), "vcon-server.toml");
            w.configure(Some("vcon_migrate"), "vcon-migrate.toml");
            w
        }

        /// Writes the configuration `file`: the catalogs in the data
        /// directory, or with `user` in the database as that login.
        fn configure(&self, user: Option<&str>, file: &str) {
            let at = |name: &str| self.dir.path().join(name);
            let mut text = format!(
                "listen = \"127.0.0.1:0\"\ndata_dir = {:?}\nmaster_key = {:?}\n\n[tls]\ncert = \
                 {:?}\nkey = {:?}\n",
                at("data"),
                at("master.key"),
                at("cert.pem"),
                at("key.pem"),
            );
            text.push_str(&crate::live_deadline::s3_tables(
                &s3_var("VCON_TEST_S3_ENDPOINT"),
                &self.bucket,
                crate::live_deadline::LIVE_DEADLINE,
            ));
            if let Some(user) = user {
                text.push_str(&pg::catalog_tables(
                    &self.db.name,
                    user,
                    &pg::dir().join("ca.pem"),
                    &at("pg.password"),
                ));
            }
            std::fs::write(at(file), text).expect("configuration");
        }

        /// A new empty database in place of the test's, migrated: what an
        /// operator makes again after a move that stopped part of the way.
        fn new_database(&mut self) {
            self.db = pg::Db::fresh();
            self.configure(Some("vcon_app"), "vcon-server.toml");
            self.configure(Some("vcon_migrate"), "vcon-migrate.toml");
            self.migrate();
        }

        fn command(&self, args: &[&str], config: &str) -> Command {
            let mut command = Command::new(env!("CARGO_BIN_EXE_vcon-server"));
            command
                .args(args)
                .arg("--config")
                .arg(self.dir.path().join(config));
            for name in ["AWS_PROFILE", "AWS_SESSION_TOKEN", "AWS_CONFIG_FILE"] {
                command.env_remove(name);
            }
            command
                .env("AWS_ACCESS_KEY_ID", s3_var("VCON_TEST_S3_ACCESS_KEY"))
                .env("AWS_SECRET_ACCESS_KEY", s3_var("VCON_TEST_S3_SECRET_KEY"))
                .env("AWS_SHARED_CREDENTIALS_FILE", "/nonexistent")
                .env("AWS_EC2_METADATA_DISABLED", "true");
            command
        }

        fn run(&self, args: &[&str], config: &str) -> Output {
            self.command(args, config)
                .output()
                .expect("the binary runs")
        }

        /// The lines a command that succeeds prints.
        fn ok(&self, args: &[&str], config: &str) -> Vec<Value> {
            let out = self.run(args, config);
            assert_eq!(
                out.status.code(),
                Some(0),
                "{args:?} with {config}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8(out.stdout)
                .expect("text")
                .lines()
                .map(|l| serde_json::from_str(l).expect("a JSON line"))
                .collect()
        }

        /// What a command that fails writes to stderr.
        fn refused(&self, args: &[&str], config: &str) -> String {
            let out = self.run(args, config);
            assert_eq!(
                out.status.code(),
                Some(1),
                "{args:?} with {config} fails: {}",
                String::from_utf8_lossy(&out.stdout)
            );
            String::from_utf8(out.stderr).expect("text")
        }

        fn migrate(&self) {
            self.ok(&["migrate"], "vcon-migrate.toml");
        }

        fn move_it(&self, extra: &[&str]) -> Output {
            let mut args = vec!["catalog", "move", "--to", "postgres"];
            args.extend_from_slice(extra);
            self.run(&args, "vcon-server.toml")
        }

        /// Starts a server under `config` and waits for its `serving`
        /// line; None, with what it wrote, when it stops first.
        fn serve(&self, config: &str) -> Result<Server, Vec<String>> {
            let mut child = self
                .command(&["serve"], config)
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
                .expect("starts");
            let stderr = child.stderr.take().expect("piped");
            let (tx, lines) = std::sync::mpsc::channel();
            let reader = Joined::spawn(move || {
                for line in std::io::BufReader::new(stderr)
                    .lines()
                    .map_while(Result::ok)
                {
                    eprintln!("server: {line}");
                    let _ = tx.send(line);
                }
            });
            let mut server = Server {
                child,
                addr: None,
                pem: self.pem.clone(),
                _reader: reader,
            };
            let deadline = Instant::now() + crate::live_deadline::LIVE_DEADLINE;
            let mut said = Vec::new();
            while server.addr.is_none() {
                match lines.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                    Ok(line) => {
                        let mut fields = line.split_whitespace();
                        if fields.any(|f| f == "serving") {
                            server.addr = fields
                                .find_map(|f| f.strip_prefix("listen="))
                                .and_then(|a| a.parse().ok());
                        }
                        said.push(line);
                    }
                    Err(_) => return Err(said),
                }
            }
            Ok(server)
        }

        fn serving(&self, config: &str) -> Server {
            self.serve(config)
                .unwrap_or_else(|said| panic!("{config}: serve never served: {said:?}"))
        }

        /// The tenant's audit export, each record without its seq, which
        /// the move does not keep.
        fn export(&self, args: &[&str], config: &str) -> Vec<Value> {
            let mut all = vec!["audit", "export"];
            all.extend_from_slice(args);
            self.ok(&all, config)
                .into_iter()
                .map(|mut record| {
                    record
                        .as_object_mut()
                        .expect("a record is an object")
                        .remove("seq");
                    record
                })
                .collect()
        }

        /// Writes the scenario into the data directory's deployment: a
        /// tenant and its keys, a user, a kept vCon replaced and erased, a
        /// held one, a deleted one and a purged one. Gives the tenant's id
        /// and the token of its key.
        fn scenario(&self) -> (String, String) {
            let config = "local.toml";
            let tenant = self.ok(&["tenant", "create", "acme"], config)[0]["id"]
                .as_str()
                .expect("id")
                .to_owned();
            let token = self.ok(
                &[
                    "key", "create", "--tenant", &tenant, "--scope", "write", "--scope", "read",
                    "--scope", "delete", "--scope", "legal", "--label", "producer",
                ],
                config,
            )[0]["token"]
                .as_str()
                .expect("a token")
                .to_owned();
            let user = self.ok(&["user", "add", "Dana"], config)[0]["id"]
                .as_str()
                .expect("a user id")
                .to_owned();
            self.ok(
                &[
                    "membership",
                    "grant",
                    &user,
                    "--tenant",
                    &tenant,
                    "--role",
                    "reader",
                ],
                config,
            );
            let server = self.serving(config);
            let mut first = None;
            for (uuid, subject) in [
                (KEPT, "kept"),
                (HELD, "held"),
                (DELETED, "deleted"),
                (PURGED, "purged"),
            ] {
                let (status, tag) =
                    server.request("POST", "/vcons", &token, &body(uuid, subject), None);
                assert_eq!(status, 201, "{subject} is stored");
                first = first.or(tag);
            }
            let (status, tag) = server.request(
                "PUT",
                &format!("/vcons/{KEPT}"),
                &token,
                &body(KEPT, "kept, replaced"),
                first.as_deref(),
            );
            assert_eq!(status, 200, "the kept vCon is replaced");
            let tag = tag.expect("a replace answers its ETag");
            let (status, _) = server.request(
                "POST",
                &format!("/vcons/{KEPT}/erase-party"),
                &token,
                r#"{"party": 1}"#,
                Some(&tag),
            );
            assert_eq!(status, 200, "a party of the kept vCon is erased");
            let (status, _) = server.request(
                "PUT",
                &format!("/legal/vcons/{HELD}/hold"),
                &token,
                "",
                None,
            );
            assert!(
                (200..300).contains(&status),
                "the held vCon is held: {status}"
            );
            let (status, _) =
                server.request("DELETE", &format!("/vcons/{DELETED}"), &token, "", None);
            assert_eq!(status, 204, "the deleted vCon is deleted");
            server.stop();
            self.ok(&["tenant", "set-retention", &tenant, "0d"], config);
            let server = self.serving(config);
            let (status, _) =
                server.request("DELETE", &format!("/vcons/{PURGED}"), &token, "", None);
            assert_eq!(status, 204, "the purged vCon is deleted");
            server.stop();
            self.ok(&["tenant", "set-retention", &tenant, "7y"], config);
            (tenant, token)
        }
    }

    /// A running server, stopped with SIGTERM, or killed when dropped.
    struct Server {
        child: Child,
        addr: Option<SocketAddr>,
        pem: String,
        _reader: Joined<()>,
    }

    impl Drop for Server {
        fn drop(&mut self) {
            if matches!(self.child.try_wait(), Ok(None)) {
                let _ = self.child.kill();
                let _ = self.child.wait();
            }
        }
    }

    impl Server {
        /// One request with the key `token`: the answer's status and its
        /// ETag. A body that starts with `{"party"` is JSON; any other is
        /// a vCon.
        fn request(
            &self,
            method: &str,
            path: &str,
            token: &str,
            body: &str,
            if_match: Option<&str>,
        ) -> (u16, Option<String>) {
            let addr = self.addr.expect("the server listens");
            let client = reqwest::Client::builder()
                .tls_certs_only([reqwest::Certificate::from_pem(self.pem.as_bytes()).expect("pem")])
                .resolve("localhost", addr)
                .no_proxy()
                .build()
                .expect("a client");
            let url = format!("https://localhost:{}{path}", addr.port());
            let method = reqwest::Method::from_bytes(method.as_bytes()).expect("a method");
            let (token, body) = (token.to_owned(), body.to_owned());
            let if_match = if_match.map(str::to_owned);
            std::thread::spawn(move || {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("a runtime")
                    .block_on(async {
                        let mut request = client.request(method, url).bearer_auth(token);
                        if let Some(tag) = if_match {
                            request = request.header("if-match", tag);
                        }
                        if !body.is_empty() {
                            let kind = if body.starts_with(r#"{"party""#) {
                                "application/json"
                            } else {
                                "application/vcon"
                            };
                            request = request.header("content-type", kind).body(body);
                        }
                        let answer = request.send().await.expect("an answer");
                        let tag = answer
                            .headers()
                            .get("etag")
                            .and_then(|t| t.to_str().ok())
                            .map(str::to_owned);
                        (answer.status().as_u16(), tag)
                    })
            })
            .join()
            .expect("the request's thread")
        }

        /// The body a read of `uuid` answers, with its status.
        fn read(&self, uuid: &str, token: &str) -> u16 {
            self.request("GET", &format!("/vcons/{uuid}"), token, "", None)
                .0
        }

        fn stop(mut self) {
            let pid = self.child.id();
            // SAFETY: the pid is our running child's.
            let sent = unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
            assert_eq!(sent, 0, "SIGTERM is sent to the server");
            let status = self.child.wait().expect("ends");
            assert!(status.success(), "the server stopped cleanly: {status:?}");
        }
    }

    /// The JSON line a move that succeeds prints.
    fn moved(out: &Output) -> Value {
        assert_eq!(
            out.status.code(),
            Some(0),
            "the move succeeds: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).expect("one JSON line")
    }

    /// The tenant's records and the admin log's, as exported.
    fn logs(w: &World, tenant: &str, config: &str) -> (Vec<Value>, Vec<Value>) {
        (
            w.export(&["--tenant", tenant], config),
            w.export(&["--admin"], config),
        )
    }

    #[test]
    fn a_deployment_moves_into_postgres_whole_and_is_served_from_there() {
        let w = World::new();
        let (tenant, token) = w.scenario();
        let (tenant_log, admin_log) = logs(&w, &tenant, "local.toml");
        w.migrate();

        let dry = moved(&w.move_it(&["--dry-run"]));
        assert_eq!(dry["dry_run"], true, "a dry run says so: {dry}");
        assert_eq!(dry["tenants"], 1, "a dry run counts the tenants: {dry}");
        assert!(dry.get("moved").is_none(), "a dry run moves nothing: {dry}");
        assert_eq!(
            pg::superuser(&w.db.name, "SELECT count(*) FROM vcon.tenant_lock")
                .expect("the database answers"),
            ["0"],
            "a dry run writes no catalog"
        );

        let report = moved(&w.move_it(&[]));
        assert_eq!(report["moved"], true, "the move says it moved: {report}");
        assert_eq!(report["tenants"], 1, "one tenant moved: {report}");
        assert_eq!(
            report["versions"], dry["versions"],
            "the dry run counted the versions the move moved"
        );
        assert!(
            w.dir.path().join("data/storage.claim.moved").exists()
                && !w.dir.path().join("data/storage.claim").exists(),
            "the data directory gave up the bucket prefix's claim"
        );

        // The tenant's log is the same, record for record; the admin log
        // is too, and each ends with the move's record.
        let (moved_tenant_log, moved_admin_log) = logs(&w, &tenant, "vcon-server.toml");
        assert_eq!(
            moved_tenant_log, tenant_log,
            "the tenant's log moved whole, its places and leaves kept"
        );
        assert_eq!(
            moved_admin_log.len(),
            admin_log.len() + 1,
            "the database's admin log records the move after the copy"
        );
        assert_eq!(
            moved_admin_log[..admin_log.len()],
            admin_log[..],
            "the admin log moved whole"
        );
        assert_eq!(
            moved_admin_log.last().expect("a record")["action"],
            "catalog_move",
            "the move is recorded"
        );

        // The data directory is not served again, and the database is,
        // with the key made before the move.
        let said = w
            .serve("local.toml")
            .err()
            .expect("the data directory's server does not start");
        assert!(
            said.iter().any(|l| l.contains("claim")),
            "it is refused the bucket prefix: {said:?}"
        );
        let server = w.serving("vcon-server.toml");
        assert_eq!(server.read(KEPT, &token), 200, "the kept vCon reads");
        assert_eq!(server.read(HELD, &token), 200, "the held vCon reads");
        assert_eq!(
            server.read(DELETED, &token),
            410,
            "the deleted vCon stays deleted"
        );
        assert_eq!(
            server.read(PURGED, &token),
            410,
            "the purged vCon stays purged"
        );
        // Under a period of 0d a delete purges at once, unless a hold
        // keeps the vCon: the hold moved with it.
        w.ok(
            &["tenant", "set-retention", &tenant, "0d"],
            "vcon-server.toml",
        );
        let (status, _) = server.request("DELETE", &format!("/vcons/{HELD}"), &token, "", None);
        assert_eq!(status, 204, "the held vCon is deleted");
        let (status, _) = server.request("GET", &format!("/legal/vcons/{HELD}"), &token, "", None);
        assert_eq!(
            status, 200,
            "the hold moved with its vCon and kept it from the purge"
        );
        server.stop();

        // A run after the move changes nothing and says it is done.
        let before = w.export(&["--admin"], "vcon-server.toml");
        let again = moved(&w.move_it(&[]));
        assert_eq!(
            again["moved"], true,
            "a second run reports the move: {again}"
        );
        assert_eq!(
            w.export(&["--admin"], "vcon-server.toml"),
            before,
            "a second run records nothing"
        );
    }

    #[test]
    fn a_move_that_stops_during_its_copy_leaves_the_data_directory_in_charge() {
        let mut w = World::new();
        let (tenant, token) = w.scenario();
        let (tenant_log, _) = logs(&w, &tenant, "local.toml");
        w.migrate();
        // The database refuses the first purged uuid: after the registry
        // and the tenant's vCons and versions were written.
        pg::superuser(
            &w.db.name,
            "CREATE FUNCTION public.refuse() RETURNS trigger LANGUAGE plpgsql AS \
             $$BEGIN RAISE EXCEPTION 'the test stops the copy'; END$$; \
             CREATE TRIGGER stop_the_copy BEFORE INSERT ON vcon.tombstone \
             FOR EACH ROW EXECUTE FUNCTION public.refuse()",
        )
        .expect("the trigger is made");
        let said = String::from_utf8(w.move_it(&[]).stderr).expect("text");
        assert!(
            said.contains("cannot be written to the database")
                && said.contains("the data directory is still in charge"),
            "the move says it stopped and what is in charge: {said}"
        );
        assert!(
            w.dir.path().join("data/storage.claim").exists()
                && !w.dir.path().join("data/storage.claim.moved").exists(),
            "the data directory kept its claim"
        );
        // The data directory serves as before; the database is refused the
        // prefix.
        let server = w.serving("local.toml");
        assert_eq!(server.read(KEPT, &token), 200, "the data directory serves");
        server.stop();
        assert!(
            w.serve("vcon-server.toml").is_err(),
            "no server serves the database's part of a copy"
        );
        // A second run on the same database is refused, and writes nothing.
        let again = w.refused(&["catalog", "move", "--to", "postgres"], "vcon-server.toml");
        assert!(
            again.contains("the database is not empty"),
            "a second run refuses the database with a copy in it: {again}"
        );
        // Moved again into a database made again, it moves whole.
        w.new_database();
        let report = moved(&w.move_it(&[]));
        assert_eq!(report["moved"], true, "the second move moves: {report}");
        // The data directory served one read since its export: the log
        // moved is the export and that read's record.
        let moved_log = w.export(&["--tenant", &tenant], "vcon-server.toml");
        assert_eq!(
            moved_log[..tenant_log.len()],
            tenant_log[..],
            "the stopped move changed nothing in the tenant's log, and the second moved it whole"
        );
        assert_eq!(
            moved_log.len(),
            tenant_log.len() + 1,
            "the read in between moved with it"
        );
    }

    #[test]
    fn a_move_that_stops_after_its_comparison_is_finished_by_the_next_run() {
        let w = World::new();
        let (_, token) = w.scenario();
        w.migrate();
        pg::superuser(
            &w.db.name,
            "CREATE FUNCTION public.refuse() RETURNS trigger LANGUAGE plpgsql AS \
             $$BEGIN RAISE EXCEPTION 'the test stops the claim'; END$$; \
             CREATE TRIGGER stop_the_claim BEFORE INSERT ON vcon.storage_claim \
             FOR EACH ROW EXECUTE FUNCTION public.refuse()",
        )
        .expect("the trigger is made");
        let said = String::from_utf8(w.move_it(&[]).stderr).expect("text");
        assert!(
            said.contains("claim"),
            "the move says the claim did not move: {said}"
        );
        // Neither side may serve: the data directory gave up its claim and
        // the database holds none.
        assert!(
            w.serve("local.toml").is_err(),
            "the data directory is not served after it gave up its claim"
        );
        assert!(
            w.serve("vcon-server.toml").is_err(),
            "the database is not served before it holds the claim"
        );
        let dry = moved(&w.move_it(&["--dry-run"]));
        assert_eq!(dry["moved"], false, "a dry run finishes nothing: {dry}");
        pg::superuser(
            &w.db.name,
            "DROP TRIGGER stop_the_claim ON vcon.storage_claim",
        )
        .expect("the trigger is dropped");
        let report = moved(&w.move_it(&[]));
        assert_eq!(
            report["moved"], true,
            "the next run finishes the move: {report}"
        );
        let server = w.serving("vcon-server.toml");
        assert_eq!(server.read(KEPT, &token), 200, "the database serves");
        server.stop();
    }

    #[test]
    fn a_move_into_a_database_that_holds_a_deployment_is_refused_before_it_writes() {
        let w = World::new();
        w.scenario();
        w.migrate();
        pg::superuser(
            &w.db.name,
            "INSERT INTO vcon.tenant_lock (tenant) VALUES ('\\x0123456789abcdef0123456789abcdef')",
        )
        .expect("the database holds a tenant's catalog");
        let said = w.refused(&["catalog", "move", "--to", "postgres"], "vcon-server.toml");
        assert!(
            said.contains("the database is not empty") && said.contains("Nothing was written"),
            "the move is refused: {said}"
        );
        assert!(
            w.dir.path().join("data/storage.claim").exists(),
            "the data directory kept its claim"
        );
    }

    #[test]
    fn a_move_to_anywhere_but_postgres_or_local_or_under_a_local_configuration_is_refused() {
        let w = World::new();
        w.scenario();
        w.migrate();
        let said = w.refused(&["catalog", "move", "--to", "sqlite"], "vcon-server.toml");
        assert!(
            said.contains("the catalogs move to postgres or to local"),
            "--to sqlite is refused: {said}"
        );
        let said = w.refused(&["catalog", "move", "--to", "local"], "local.toml");
        assert!(
            said.contains("catalog.backend = \"postgres\""),
            "a local configuration is refused with what to run under: {said}"
        );
    }

    /// Removes the data directory's catalogs and claim files, as an
    /// operator does once a backup holds them.
    fn empty_data_directory(w: &World) {
        let data = w.dir.path().join("data");
        for name in ["server.sqlite", "server.sqlite-wal", "server.sqlite-shm"] {
            let _ = std::fs::remove_file(data.join(name));
        }
        for name in [
            "storage.claim",
            "storage.claim.moved",
            "storage.claim.moving",
        ] {
            let _ = std::fs::remove_file(data.join(name));
        }
        let _ = std::fs::remove_dir_all(data.join("tenants"));
    }

    #[test]
    fn a_deployment_moves_into_postgres_and_back_whole() {
        let w = World::new();
        let (tenant, token) = w.scenario();
        w.migrate();
        moved(&w.move_it(&[]));
        // Served from the database, it stores one more.
        let server = w.serving("vcon-server.toml");
        let later = "01a07da8-c2bb-83e5-b9a2-279e0d16bc45";
        let (status, _) = server.request("POST", "/vcons", &token, &body(later, "later"), None);
        assert_eq!(status, 201, "the database stores");
        server.stop();
        let (tenant_log, admin_log) = logs(&w, &tenant, "vcon-server.toml");

        let back = |extra: &[&str]| {
            let mut args = vec!["catalog", "move", "--to", "local"];
            args.extend_from_slice(extra);
            w.run(&args, "vcon-server.toml")
        };
        let said = w.refused(&["catalog", "move", "--to", "local"], "vcon-server.toml");
        assert!(
            said.contains("holds catalogs or a claim") && said.contains("server.sqlite"),
            "the data directory's old catalogs are refused, by name: {said}"
        );
        empty_data_directory(&w);
        // The root key of a registry that was under OpenBao or Vault.
        let root = w.dir.path().join("data/registry.key");
        std::fs::write(&root, b"left behind").expect("a file");
        let said = w.refused(&["catalog", "move", "--to", "local"], "vcon-server.toml");
        assert!(
            said.contains("(registry.key)") && said.contains("Nothing was written"),
            "the copy would not open beside it, so it is refused first: {said}"
        );
        std::fs::remove_file(&root).expect("removed");
        let dry = moved(&back(&["--dry-run"]));
        assert_eq!(dry["dry_run"], true, "a dry run says so: {dry}");
        assert!(
            !w.dir.path().join("data/server.sqlite").exists(),
            "a dry run writes nothing"
        );
        let report = moved(&back(&[]));
        assert_eq!(
            report["moved"], true,
            "the move back says it moved: {report}"
        );
        assert_eq!(report["tenants"], 1, "one tenant moved back: {report}");

        let (local_tenant_log, local_admin_log) = logs(&w, &tenant, "local.toml");
        assert_eq!(
            local_tenant_log, tenant_log,
            "the tenant's log moved back whole, its places and leaves kept"
        );
        assert_eq!(
            local_admin_log[..admin_log.len()],
            admin_log[..],
            "the admin log moved back whole"
        );
        assert_eq!(
            local_admin_log.last().expect("a record")["target"],
            "local",
            "the move back is recorded"
        );
        assert!(
            w.serve("vcon-server.toml").is_err(),
            "the database is not served after the move back"
        );
        let server = w.serving("local.toml");
        assert_eq!(server.read(KEPT, &token), 200, "the kept vCon reads");
        assert_eq!(
            server.read(later, &token),
            200,
            "the vCon stored in the database reads"
        );
        assert_eq!(
            server.read(PURGED, &token),
            410,
            "the purged vCon stays purged"
        );
        server.stop();
        let again = moved(&back(&[]));
        assert_eq!(
            again["moved"], true,
            "a second run reports the move: {again}"
        );
    }

    #[test]
    fn a_move_back_cut_off_before_the_bucket_moved_is_refused_and_after_it_is_finished() {
        let w = World::new();
        let (_, token) = w.scenario();
        w.migrate();
        moved(&w.move_it(&[]));
        empty_data_directory(&w);
        let data = w.dir.path().join("data");
        // Cut off after the copy, with the data directory's new claim
        // written and the bucket still the database's.
        std::fs::write(
            data.join("storage.claim.moving"),
            "0123456789abcdef0123456789abcdef\n",
        )
        .expect("a claim the bucket does not hold");
        let said = w.refused(&["catalog", "move", "--to", "local"], "vcon-server.toml");
        assert!(
            said.contains("the copy is not trusted") && said.contains("remove server.sqlite"),
            "a copy whose bucket never moved is refused, with what to remove: {said}"
        );
        let server = w.serving("vcon-server.toml");
        assert_eq!(
            server.read(KEPT, &token),
            200,
            "the database is still in charge"
        );
        server.stop();
        // Cut off after the bucket moved: the next run finishes.
        empty_data_directory(&w);
        moved(&w.run(&["catalog", "move", "--to", "local"], "vcon-server.toml"));
        std::fs::rename(
            data.join("storage.claim"),
            data.join("storage.claim.moving"),
        )
        .expect("the claim is put back as cut off");
        assert!(
            w.serve("local.toml").is_err(),
            "the data directory is not served before its claim is settled"
        );
        let report = moved(&w.run(&["catalog", "move", "--to", "local"], "vcon-server.toml"));
        assert_eq!(
            report["moved"], true,
            "the next run finishes the move: {report}"
        );
        let server = w.serving("local.toml");
        assert_eq!(server.read(KEPT, &token), 200, "the data directory serves");
        server.stop();
    }
}
