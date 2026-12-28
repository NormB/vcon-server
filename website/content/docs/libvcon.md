+++
title = "libvcon for C"
description = "Check and build vCons from a C program, such as a SIP proxy, with libvcon: build and install it, a complete example, who owns which memory, what a program that forks must share, the results, and what a call costs."
weight = 70

[extra]
group = "reference"
recording_law = true
+++

`libvcon` is a C library with two jobs. It **checks** a vCon by the rules of
vcon-server and refuses in the server's words, and it **builds** a vCon from a
finished call. It is made for programs in C that handle calls, such as a SIP
proxy. It is the [`vcon` library](@/docs/library.md) behind five C functions.

It keeps no state, opens no file and no socket, starts no thread and reads no
clock. It does not send a vCon anywhere: that waits on a network, and is your
program's to do ([HTTP API](@/docs/http-api.md), [producers](@/docs/producers.md)).

The library is new in release 0.7.0. It has a version of its own, apart from the
server's: 0.1.1 in release 0.7.4, and 0.1.2 after it. Its interface may change in
any 0.y version. A changed interface has a new soname, so a program never runs
with the wrong one.

**If you have version 0.1.0, replace it.** The releases 0.7.0 to 0.7.3 all
carried that number, and `0.1.0-1` as Debian packages, though the code changed in
each. Release 0.7.3 repaired a
[security fault](https://github.com/NormB/vcon-server/security/advisories/GHSA-4whw-p35r-jhcp):
a vCon with long lists could hold a program that checks it. The number 0.1.0
does not say whether you have that repair. From 0.1.1 on it is in. From 0.7.4 on,
the version is a new one in each release that changes the code. Restart the
programs that use the library after you replace it.

## Install it

It runs on Linux on x86_64 and aarch64, and needs the C library and
`libgcc_s`, nothing else. Each server release from 0.7.0 on has an archive of
it for each architecture, and the Debian packages `libvcon0.1` and
`libvcon-dev`, on [GitHub](https://github.com/NormB/vcon-server/releases).
To build it instead, use a checkout of
[the repository](https://github.com/NormB/vcon-server). That needs Rust 1.99
or later, a C compiler and curl:

```sh
scripts/libvcon.sh tools
scripts/libvcon.sh install build
sudo cp -a build/usr/local/. /usr/local/
sudo ldconfig
```

The first command downloads [cargo-c](https://github.com/lu-zero/cargo-c) and
[cbindgen](https://github.com/mozilla/cbindgen), each checked by its SHA-256.
The second makes `libvcon.so`, `libvcon.a`, `vcon.h` and `vcon.pc`. Check that
a program finds the library:

```sh
pkg-config --modversion vcon
```

```text
0.1.2
```

If it says that `vcon` is not found, set
`PKG_CONFIG_PATH=/usr/local/lib/pkgconfig`.

## A complete program

It writes the vCon of a call that ended, then checks that one and one it
received. CI compiles and runs it as it is here
([`hangup.c`](https://github.com/NormB/vcon-server/blob/main/crates/vcon-capi/examples/hangup.c)):

```c
/* What a SIP proxy does when a call ends: it writes the vCon of the call to
 * a file, and checks a vCon that it received. */
#include <stdio.h>
#include <string.h>
#include <time.h>

#include <vcon.h>

static vcon_str str(const char *text) {
  vcon_str out = {text, strlen(text)};
  return out;
}

static int write_call(const char *path) {
  struct timespec now;
  clock_gettime(CLOCK_REALTIME, &now);
  int64_t now_ms = (int64_t)now.tv_sec * 1000 + now.tv_nsec / 1000000;

  /* One process makes one vCon here, so the sequence is 0. Workers that
   * share a host's name share a clock: see "In a program that forks". */
  char uuid[37];
  if (vcon_make_uuid((uint64_t)now_ms, 0, str("edge1.example.com"), uuid) != VCON_OK)
    return -1;

  vcon_party parties[2] = {
      {.sip = str("sip:alice@example.com"), .name = str("Alice")},
      {.tel = str("tel:+12025550142")},
  };
  vcon_call call = {
      .size = sizeof call,
      .uuid = str(uuid),
      .created_ms = now_ms,
      .start_ms = now_ms - 45000, /* it rang for 3 s */
      .duration_ms = 42000,
      .parties = parties,
      .n_parties = 2,
  };
  vcon_error error = {.size = sizeof error};
  vcon_buf vcon;
  if (vcon_build(&call, &vcon, &error) != VCON_OK) {
    fprintf(stderr, "no vCon: %s at %s: %s\n", error.kind, error.at, error.text);
    return -1;
  }

  FILE *file = fopen(path, "wb");
  int written = file && fwrite(vcon.data, 1, vcon.len, file) == vcon.len;
  if (file && fclose(file) != 0) written = 0;
  vcon_free(&vcon);
  if (written) printf("%s: written\n", path);
  return written ? 0 : -1;
}

static void check(const char *name, const char *body, size_t len) {
  vcon_error error = {.size = sizeof error};
  vcon_buf warnings;
  switch (vcon_check(NULL, body, len, &warnings, &error)) {
  case VCON_OK:
    printf("%s: ok, warnings: %.*s\n", name, (int)warnings.len, warnings.data);
    vcon_free(&warnings);
    break;
  case VCON_INVALID:
    printf("%s: refused, %s\n  rule %s at %s\n  %s\n", name, error.kind,
           error.rule[0] ? error.rule : "-", error.at[0] ? error.at : "-",
           error.text);
    break;
  default: /* a wrong use, a bug, or a result of a later version */
    printf("%s: not checked, %s: %s\n", name, error.kind, error.text);
  }
}

int main(void) {
  static const char received[] =
      "{\"vcon\":\"0.5.0\",\"uuid\":\"01a07da8-c2bb-83e5-b9a2-279e0d16bc46\","
      "\"created_at\":\"yesterday\",\"parties\":[]}";
  char body[4096];

  if (write_call("call.vcon") != 0) return 1;
  FILE *file = fopen("call.vcon", "rb");
  if (!file) return 1;
  size_t len = fread(body, 1, sizeof body, file);
  fclose(file);
  check("call.vcon", body, len);
  check("received", received, strlen(received));
  return 0;
}
```

```sh
cc -Wall hangup.c -o hangup $(pkg-config --cflags --libs vcon)
./hangup
```

```text
call.vcon: written
call.vcon: ok, warnings: [{"at":"/parties/0/validation","kind":"bad-party","rule":"4.4.7-should-validation","text":"validation SHOULD be provided when name is."}]
received: refused, bad-date
  rule 4.1.5-date at /created_at
  created_at is an RFC 3339 date and time with an offset.
```

A warning is advice of the draft and no refusal. This one says that the
party's name was not verified: `libvcon` cannot know, so it does not claim it.

## What a build writes

Always the 0.5.0 syntax: the parties, and one session with the start of the
call, its duration and its parties, the caller first.

| The call | `duration_ms` | Also give | The dialog |
|---|---|---|---|
| Answered | from the answer to the end | nothing | none |
| Answered and recorded | from the answer to the end | `recording_url` (https), `recording_sha512` (64 raw bytes), and best `recording_type` | a `recording`, by URL and hash |
| Not answered | `-1` | `disposition`: `no-answer`, `congestion`, `failed`, `busy`, `hung-up` or `voicemail-no-message` | an `incomplete` one with that disposition |

- A structure of the library starts with its `size`. Set the whole structure
  to zero, then `size`, then what you have, as the example does. A member of
  length 0 is not given.
- Text is UTF-8. A name from a SIP header can be anything: a value that is not
  UTF-8 is refused with `VCON_USAGE`.
- Addresses and numbers are written as you give them. Where
  [the law](@/docs/recording-law.md) asks you to mask them, mask them first.
- The start of a dialog is `start_ms`. The SIP `Call-ID` is not written.
- `gzip = 1` writes the same vCon gzipped.

## The results

| Result | Means |
|---|---|
| `VCON_OK` | Done. The error structure is not touched. |
| `VCON_INVALID` | `vcon_check`: the server's rules refuse this body. |
| `VCON_BAD_CALL` | `vcon_build`: a value of the call is wrong or missing. `at` is the place it would have in the vCon. |
| `VCON_USAGE` | Your program called the function wrongly: a NULL, a wrong `size`, an unknown flag, or text that is not UTF-8. |
| `VCON_INTERNAL` | A bug in the library. It was caught, and the next call works. Please [report it](https://github.com/NormB/vcon-server/issues). |

Take any other value as a failure: a later version may add one. On every
result but `VCON_OK` the library fills your `vcon_error`: `kind` is the word of
the server's [problem type](@/problems/_index.md), such as `bad-event`, `rule`
and `at` say which rule is broken and where, and `text` is one sentence for a
log. None of them repeats the vCon, so a sender cannot write into your log.
The error may be NULL.

`vcon_check` verifies no signature and decrypts nothing. It judges by the rules
of a server with no settings of its own. `vcon_check_opts` relaxes two rules,
names the extensions you support, and bounds what a gzipped body may inflate
to (64 MiB unless you say otherwise, as the server does). A server also refuses
a request body of more than 16 MiB: that bound is yours to keep. Since 0.1.1 a
vCon whose JSON values would take more than 64 MiB of memory is `too-large`,
before the library allocates for them.

## Who owns the memory

- What you pass in is yours. The library reads it during the call and keeps no
  pointer to it.
- What it gives you is a `vcon_buf`. Free it with `vcon_free`, never with
  `free`, in the process that got it. It has no NUL at its end.
- Do not change its `data` or `len`: `vcon_free` needs both as they were given.
  To write it in parts, keep an offset of your own.
- Its pointer must not go into shared memory: another process would read
  another address space. Copy the bytes there, then call `vcon_free`.
- When there is no memory left, the library ends the process, as many
  programs do. Bound the length of what you check.

## In a program that forks

Call the library before the fork, after it, or both. Nothing is shared, so
calls from several threads are safe too.

Uuids need care. One is made of the milliseconds, 12 bits of your own and a
hash of the host's name. Two workers that count each for themselves can make
the same uuid. Keep one clock in shared memory, and let every worker take its
time and its 12 bits from it in one step:

```c
static inline int64_t now_ms(void) {
  struct timespec now;
  clock_gettime(CLOCK_REALTIME, &now);
  return (int64_t)now.tv_sec * 1000 + now.tv_nsec / 1000000;
}

static inline uint64_t next_tick(uint64_t *last) {
  uint64_t before = __atomic_load_n(last, __ATOMIC_RELAXED), next;
  do {
    next = (uint64_t)now_ms() << 12;
    if (next <= before) next = before + 1;
  } while (!__atomic_compare_exchange_n(last, &before, next, 0,
                                        __ATOMIC_RELAXED, __ATOMIC_RELAXED));
  return next;
}
```

```c
uint64_t tick = next_tick(shared);
vcon_make_uuid(tick >> 12, (uint16_t)(tick & 0xfff), host, uuid);
```

Each tick is above the one before, in whichever worker, so no uuid comes
twice, also when the clock steps back. A separate counter is not enough: a
worker can be stopped between reading the time and taking its number. `shared`
starts at 0. Two instances on one machine need a `host` each.

## What a call costs

It costs processor time in the worker that makes it, in proportion to its
length. Measured on 2026-12-23 on one core of a 14-core aarch64 host, with
version 0.1.0:

| Call | Length | Median | Longest |
|---|---|---|---|
| `vcon_build` | 2 KiB | 4 µs | 71 µs, of 2,000 |
| `vcon_check` | 2 KiB | 8 µs | 72 µs, of 2,000 |
| `vcon_check`, one long text | 1 MiB | 0.2 ms | 0.3 ms, of 200 |
| `vcon_check`, 1,800 text dialogs | 1 MiB | 4.1 ms | 4.6 ms, of 200 |

Run `scripts/libvcon.sh cost build` to measure your own machine.

## A server that must not stop

- `vcon_check` works for as long as its input is long. Do not give it a body
  without a limit in the middle of a call's signaling.
- Writing a file or sending a vCon waits. Do it where your program may wait,
  and decide what happens to a vCon that could not be sent.
- A bug in the library is `VCON_INTERNAL` and prints a line to standard error.
  A wrong pointer from your program cannot be caught.

## When a step fails

| Message | Do |
|---|---|
| `cannot open shared object file: libvcon.so.0.1` | Run `sudo ldconfig`; `/usr/local/lib` must be in the loader's path. |
| `the size of call is ..., not ...` | The program was compiled with the header of another version, or `size` is not set, or the installed library is older than the header. Compile it again, or install the newer library. |
| `cargo-c ... is not there` | Run `scripts/libvcon.sh tools`. |
