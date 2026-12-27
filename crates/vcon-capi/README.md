# libvcon

A C library for [vCons](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/),
the IETF conversation-record format, for programs such as a SIP proxy. It
checks a vCon by the rules and in the words of
[vcon-server](https://github.com/NormB/vcon-server), and builds one from a
finished call.

[Its page on vcon-server.com](https://vcon-server.com/docs/libvcon/) has a
complete example, the results, who owns which memory, and what a program that
forks must share. The interface is
[`vcon.h`](https://github.com/NormB/vcon-server/blob/main/crates/vcon-capi/assets/vcon.h).

**Status: version 0.1.1.** The library is new in release 0.7.0 of vcon-server.
The interface may change in any 0.y version; a changed one has a new soname.

```c
int vcon_check(const vcon_check_opts *opts, const void *body, size_t len,
               vcon_buf *warnings, vcon_error *error);
int vcon_build(const vcon_call *call, vcon_buf *out, vcon_error *error);
int vcon_make_uuid(uint64_t unix_ms, uint16_t seq, vcon_str host, char out[37]);
void vcon_free(vcon_buf *buf);
const char *vcon_version(void);
```

- No state, no file, no socket, no thread, no clock and no random numbers.
  Calls before a fork, after it and from several threads are safe.
- It needs the C library and `libgcc_s` alone.
- A panic in the library is the result `VCON_INTERNAL` and does not end the
  program. So it must be built with `panic = "unwind"`, the default.

## Build it

From a checkout of the repository, with Rust 1.99 or later:

```sh
scripts/libvcon.sh tools            # cargo-c and cbindgen, pinned
scripts/libvcon.sh install build    # build/usr/local/{include,lib}
scripts/libvcon.sh test build       # needs valgrind and strace
```

## Work on it

- `src/lib.rs` is the interface. `assets/vcon.h` is made from it and committed:
  run `scripts/libvcon.sh header --write` after a change.
- `src/border.rs` reads and writes every pointer. `src/check.rs` and
  `src/call.rs` hold no unsafe code; the rules are those of the `vcon` crate.
- The version in `Cargo.toml` is the library's own. In 0.y, raise y for a
  change that breaks the ABI and z for any other, also one in the `vcon` crate.
  `scripts/libvcon.sh abi` compares the ABI with the newest release, and
  `scripts/libvcon.sh version` fails when the code changed since then and the
  version did not.

## License

Licensed under either of the [Apache License, Version 2.0](https://github.com/NormB/vcon-server/blob/main/LICENSE-APACHE)
or the [MIT License](https://github.com/NormB/vcon-server/blob/main/LICENSE-MIT),
at your option. A program under GPL version 2 alone can take it under the MIT
License.
