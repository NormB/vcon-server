/* SPDX-License-Identifier: MIT OR Apache-2.0 */
/* SPDX-FileCopyrightText: The vcon-server contributors */
/*
 * libvcon: check a vCon, and build one from a finished call.
 * https://vcon-server.com/docs/libvcon/
 *
 * Made by cbindgen from crates/vcon-capi/src/lib.rs: change it there. */

#ifndef VCON_H
#define VCON_H

#include <stddef.h>
#include <stdint.h>

/**
 * Done.
 */
#define VCON_OK 0

/**
 * vcon_check: not a vCon that the rules take.
 */
#define VCON_INVALID 1

/**
 * vcon_build: a value of the call is wrong; the error says which.
 */
#define VCON_BAD_CALL 2

/**
 * The function was called wrongly: a NULL, a wrong `size`, an unknown flag,
 * or text that is not UTF-8.
 */
#define VCON_USAGE 3

/**
 * A bug in the library, caught before it reached the caller. A later version
 * may add a result: take an unknown one as a failure.
 */
#define VCON_INTERNAL 4

/**
 * For `allow`: take a vCon with no `vcon` member (rule 4.1.1-present).
 */
#define VCON_ALLOW_UNVERSIONED 1

/**
 * For `allow`: take a member that no draft defines and that `extensions`
 * does not account for (rules 4.1.3-members and 2.5-member-name).
 */
#define VCON_ALLOW_UNLISTED_MEMBERS 2

/**
 * Text or bytes with a length; no NUL is needed. A length of 0 is "not
 * given", whatever the pointer. Text is UTF-8. The library reads it during
 * the call only, and keeps no pointer to it.
 */
typedef struct {
  /**
   * The first byte.
   */
  const char *s;
  /**
   * How many bytes.
   */
  size_t len;
} vcon_str;

/**
 * How vcon_check judges. Zero it, set `size`, then what you need.
 */
typedef struct {
  /**
   * sizeof(vcon_check_opts)
   */
  size_t size;
  /**
   * VCON_ALLOW_* flags; one that is unknown is VCON_USAGE.
   */
  uint32_t allow;
  /**
   * The most bytes that inflating a gzipped body may give; 0 is 64 MiB.
   */
  uint64_t max_inflated;
  /**
   * The media type the body came with; optional.
   */
  vcon_str content_type;
  /**
   * The extensions you support in "critical"; NULL when there are none.
   */
  const vcon_str *supported;
  /**
   * How many there are.
   */
  size_t n_supported;
} vcon_check_opts;

/**
 * Bytes the library allocated in the heap of this process, with no NUL at
 * the end. Give them back with vcon_free, never with free(), and in the
 * process that got them: the pointer must not go into shared memory. Do not
 * change data or len: vcon_free needs both as they were given. To send the
 * bytes in parts, keep an offset of your own. A function that is given one
 * overwrites it and does not free what it held.
 */
typedef struct {
  /**
   * The first byte, or NULL.
   */
  char *data;
  /**
   * How many bytes.
   */
  size_t len;
} vcon_buf;

/**
 * Why a call failed, in the caller's own memory. Set `size` before the call.
 * It is filled on every result but VCON_OK, unless its `size` is wrong. Each
 * text ends with a NUL. It repeats nothing of a vCon that was checked, so it
 * is safe to log.
 */
typedef struct {
  /**
   * sizeof(vcon_error)
   */
  size_t size;
  /**
   * 1 when a text was too long and is cut, at a whole character.
   */
  int cut;
  /**
   * The word vcon-server uses, such as "bad-event"; "usage" and "internal"
   * for those two results.
   */
  char kind[32];
  /**
   * The rule that is broken, such as "4.3.4-party", or "".
   */
  char rule[48];
  /**
   * Where, as a JSON pointer such as "/events/0/party", or "".
   */
  char at[128];
  /**
   * One sentence for a log.
   */
  char text[256];
} vcon_error;

/**
 * One party of a call, written as given: to mask an address, mask it before
 * you give it. At least one of the three is needed.
 */
typedef struct {
  /**
   * A SIP URI.
   */
  vcon_str sip;
  /**
   * A telephone number, best as a tel: URI.
   */
  vcon_str tel;
  /**
   * A name for a person to read.
   */
  vcon_str name;
} vcon_party;

/**
 * A finished call. Zero it, set `size`, then what you have.
 */
typedef struct {
  /**
   * sizeof(vcon_call)
   */
  size_t size;
  /**
   * Required; vcon_make_uuid makes one.
   */
  vcon_str uuid;
  /**
   * When the vCon is made, in milliseconds since 1970, UTC. Required.
   */
  int64_t created_ms;
  /**
   * When the call started, in the same unit. Required. It is the start of
   * the session and of its dialog.
   */
  int64_t start_ms;
  /**
   * From the answer to the end, in milliseconds; -1 when the call was not
   * answered.
   */
  int64_t duration_ms;
  /**
   * One or more; the first is the caller.
   */
  const vcon_party *parties;
  /**
   * How many there are.
   */
  size_t n_parties;
  /**
   * Optional.
   */
  vcon_str subject;
  /**
   * Required when the call was not answered, and refused when it was:
   * "no-answer", "congestion", "failed", "busy", "hung-up" or
   * "voicemail-no-message".
   */
  vcon_str disposition;
  /**
   * Optional: where the recording of an answered call is; https.
   */
  vcon_str recording_url;
  /**
   * Its media type, such as "audio/x-wav"; optional.
   */
  vcon_str recording_type;
  /**
   * The SHA-512 of the recording: 64 raw bytes. Required with the URL.
   */
  vcon_str recording_sha512;
  /**
   * 1 writes the vCon gzipped.
   */
  int gzip;
} vcon_call;

#ifdef __cplusplus
extern "C" {
#endif // __cplusplus

/**
 * Checks `len` bytes at `body`: a vCon that is unsigned, signed or encrypted,
 * gzipped or not. No signature is verified and nothing is decrypted.
 *
 * `opts` may be NULL. `warnings` may be NULL; else VCON_OK puts a JSON array
 * there, to be freed with vcon_free: an object with "rule", "kind", "at" and
 * "text" for each advice of the draft that the vCon does not follow. `error`
 * may be NULL. Every other result leaves `warnings` {NULL, 0}.
 *
 * Returns VCON_OK, VCON_INVALID, VCON_USAGE or VCON_INTERNAL.
 */
int vcon_check(const vcon_check_opts *opts,
               const void *body,
               size_t len,
               vcon_buf *warnings,
               vcon_error *error);

/**
 * Builds the vCon of a finished call, in the 0.5.0 syntax, and puts it in
 * `out`, to be freed with vcon_free. `error` may be NULL. Every result but
 * VCON_OK leaves `out` {NULL, 0}.
 *
 * Returns VCON_OK, VCON_BAD_CALL, VCON_USAGE or VCON_INTERNAL.
 */
int vcon_build(const vcon_call *call, vcon_buf *out, vcon_error *error);

/**
 * Makes a version 8 uuid as section 4.1.2 of the vCon draft recommends: the
 * time, 12 bits of the caller's, and a hash of the host's name. Writes 36
 * characters and a NUL to `out`.
 *
 * Only the low 12 bits of `seq` count. Two calls with the same `unix_ms`,
 * `seq` and `host` give the same uuid, so workers that share a host's name
 * must share one counter of time and sequence, and two instances on one
 * machine need a `host` each.
 *
 * Returns VCON_OK, VCON_USAGE (a NULL, an empty `host`, or a time that does
 * not fit 48 bits; `out` is then "") or VCON_INTERNAL.
 *
 */
int vcon_make_uuid(uint64_t unix_ms, uint16_t seq, vcon_str host, char out[37]);

/**
 * Frees what vcon_check or vcon_build gave, and sets `buf` to {NULL, 0}, so
 * that a second call does nothing. NULL and {NULL, 0} are fine.
 */
void vcon_free(vcon_buf *buf);

/**
 * The version of the library in use, such as "0.1.0": static, never freed.
 */
const char *vcon_version(void);

#ifdef __cplusplus
}  // extern "C"
#endif  // __cplusplus

#endif  /* VCON_H */
