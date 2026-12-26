# vcon-client

One small program and a Rust library to use a
[vcon-server](https://github.com/NormB/vcon-server) from another machine:
store vCons, read them back, list them, check them before you send them, and
compare your files with what the server holds.

**It is for this vcon-server, github.com/NormB/vcon-server.** It does not work
with the Conserver, the vcon-server of
[vcon-dev](https://github.com/vcon-dev/vcon-server), whose API differs.

**Status: 0.7.3 released.** The command line, the output and the library may
change in any release before 1.0.

## The program

Each release has it for Linux on x86_64 and aarch64, as an archive
and as a Debian package:
[install the client](https://vcon-server.com/docs/install/#install-the-client).
It reads the client file that `vcon-server tui` reads, too:

```toml
url = "https://vcon.example.com:8443"
key_file = "/home/me/.config/vcon-server/client.token"
ca = "/usr/local/share/vcon-server/ca.pem"
```

```sh
vcon-client --client client.toml store calls/ --journal calls.journal
vcon-client --client client.toml get 01a07da8-c2bb-83e5-b9a2-279e0d16bc46 --out call.vcon
vcon-client --client client.toml list --since 2026-10-25T00:00:00Z
vcon-client check calls/
vcon-client --client client.toml verify calls/ --server
```

Results go to standard output, one JSON object a line; the last line of
standard error is a report. `vcon-client --help` lists the exit codes. The key
comes from a file that other users cannot read, or from an open file
descriptor (`--key-fd`), never from the command line.
[The page on vcon-server.com](https://vcon-server.com/docs/vcon-client/)
describes every command, how a stopped run goes on, and what `verify` proves.

It has no command that administers a server, replaces a vCon or deletes one.

## The library

It blocks: no async runtime is needed.

```rust,no_run
use std::path::Path;

use vcon_client::{Client, ClientFile, Rules, check};

let vcon = std::fs::read("call.vcon")?;
// The rules of the server, without a network.
if let Err(problem) = check(&vcon, &Rules::default()) {
    panic!("the server would refuse it: {problem}");
}
let client = Client::from_file(&ClientFile::read(Path::new("client.toml"))?)?;
// The same bytes can be sent again at any time: nothing is stored twice.
let stored = client.store(&vcon)?;
println!("version {}, new: {}", stored.version, stored.new);
assert!(client.verify(&vcon, None)?.same);
Ok::<(), Box<dyn std::error::Error>>(())
```

## On the network

- It connects with `https` only, and offers the post-quantum key exchange
  X25519MLKEM768 first. The profile `cnsa2` takes ML-KEM-1024 and ML-DSA-87
  alone, and `approved` leaves out what no NIST standard approves. They are the
  three TLS profiles of the server. `--no-classical-tls` refuses a server
  without ML-KEM under each of them.
- It trusts the authorities of the system (`SSL_CERT_FILE` and `SSL_CERT_DIR`
  name others), or only those in the file you give.
- It follows no redirect, uses no proxy, and limits the time and the size of
  every answer.
- While the server is busy or does not answer, it repeats a request for a
  limited time, and waits as long as `Retry-After` says.

## Links

- [The page: every command, exit code and limit](https://vcon-server.com/docs/vcon-client/)
- [Source](https://github.com/NormB/vcon-server/tree/main/crates/vcon-client)
- [AI policy](https://github.com/NormB/vcon-server/blob/main/AI_POLICY.md): how AI coding agents take part in the project

## License

Licensed under either of the [Apache License, Version 2.0](https://github.com/NormB/vcon-server/blob/main/LICENSE-APACHE)
or the [MIT License](https://github.com/NormB/vcon-server/blob/main/LICENSE-MIT),
at your option.
