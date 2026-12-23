/* SPDX-License-Identifier: MIT OR Apache-2.0 */
/* SPDX-FileCopyrightText: The vcon-server contributors */
/*
 * Every function and every result but VCON_INTERNAL (panic.c), as a C
 * program meets them: through the installed header and library. */
#include "common.h"

static int has(vcon_buf buf, const char *text) {
  size_t len = strlen(text), i;
  for (i = 0; i + len <= buf.len; i++)
    if (memcmp(buf.data + i, text, len) == 0) return 1;
  return 0;
}

/* Builds `call`, checks what was written, and gives it. */
static vcon_buf built(const vcon_call *call) {
  vcon_error error = an_error();
  vcon_buf out;
  CHECK(vcon_build(call, &out, &error) == VCON_OK, error.text);
  CHECK(vcon_check(NULL, out.data, out.len, NULL, &error) == VCON_OK, error.text);
  return out;
}

static void builds(void) {
  vcon_party parties[2];
  vcon_call call;
  vcon_buf out;
  static const char sha512[64] = {7};

  two_parties(parties);
  call = a_call(parties, 2);
  call.subject = str("A test");
  out = built(&call);
  CHECK(has(out, "\"subject\":\"A test\""), "the subject");
  CHECK(has(out, "\"duration\":42.5"), "seconds");
  CHECK(has(out, "\"dialog\":[]"), "no dialog");
  vcon_free(&out);
  CHECK(out.data == NULL && out.len == 0, "vcon_free empties the buffer");
  vcon_free(&out);
  vcon_free(NULL);

  call.recording_url = str("https://example.com/a.wav");
  call.recording_type = str("audio/x-wav");
  call.recording_sha512.s = sha512;
  call.recording_sha512.len = sizeof sha512;
  out = built(&call);
  CHECK(has(out, "\"type\":\"recording\""), "a recording");
  vcon_free(&out);

  call = a_call(parties, 2);
  call.duration_ms = -1;
  call.disposition = str("busy");
  call.gzip = 1;
  out = built(&call);
  CHECK((unsigned char)out.data[0] == 0x1f, "gzipped");
  vcon_free(&out);
}

static void refuses_a_bad_call(void) {
  vcon_party parties[2];
  vcon_call call;
  vcon_error error = an_error();
  vcon_buf out;

  two_parties(parties);
  call = a_call(parties, 2);
  call.duration_ms = -1;
  out.data = NULL;
  out.len = 5;
  CHECK(vcon_build(&call, &out, &error) == VCON_BAD_CALL, "no disposition");
  CHECK(out.data == NULL && out.len == 0, "no buffer");
  CHECK(strcmp(error.kind, "bad-dialog") == 0, error.kind);
  CHECK(strcmp(error.at, "/dialog/0/disposition") == 0, error.at);
  CHECK(error.rule[0] == '\0' && error.text[0] != '\0' && !error.cut, "texts");
}

static void refuses_a_wrong_use(void) {
  vcon_party parties[2];
  vcon_call call;
  vcon_check_opts opts;
  vcon_error error = an_error();
  vcon_buf out;
  char uuid[37];

  two_parties(parties);
  call = a_call(parties, 2);
  CHECK(vcon_build(NULL, &out, &error) == VCON_USAGE, "no call");
  CHECK(strcmp(error.kind, "usage") == 0, error.kind);
  CHECK(vcon_build(&call, NULL, &error) == VCON_USAGE, "no out");
  call.size++;
  CHECK(vcon_build(&call, &out, NULL) == VCON_USAGE, "a larger call");
  call.size = 0;
  CHECK(vcon_build(&call, &out, NULL) == VCON_USAGE, "a call with no size");
  call = a_call(NULL, 2);
  CHECK(vcon_build(&call, &out, &error) == VCON_USAGE, "NULL parties");
  call = a_call(parties, 2);
  call.subject = str("\xff");
  CHECK(vcon_build(&call, &out, &error) == VCON_USAGE, "not UTF-8");
  call = a_call(parties, 2);
  error.size--;
  CHECK(vcon_build(&call, &out, &error) == VCON_USAGE, "a smaller error");
  CHECK(out.data == NULL, "and nothing was built");
  error = an_error();

  CHECK(vcon_check(NULL, NULL, 0, NULL, &error) == VCON_USAGE, "no body");
  memset(&opts, 0, sizeof opts);
  CHECK(vcon_check(&opts, "{}", 2, NULL, &error) == VCON_USAGE, "no size");
  opts.size = sizeof opts;
  opts.allow = 128;
  CHECK(vcon_check(&opts, "{}", 2, NULL, &error) == VCON_USAGE, "a flag");

  CHECK(vcon_make_uuid(1, 0, str(NULL), uuid) == VCON_USAGE, "no host");
  CHECK(uuid[0] == '\0', "and no text");
  CHECK(vcon_make_uuid(1, 0, str("example.com"), NULL) == VCON_USAGE, "no out");
}

static void checks(void) {
  static const char old[] =
      "{\"uuid\":\"01a07da8-c2bb-83e5-b9a2-279e0d16bc46\","
      "\"created_at\":\"2026-10-23T12:00:00Z\",\"parties\":[{\"name\":\"A\"}]}";
  vcon_check_opts opts;
  vcon_error error = an_error();
  vcon_buf warnings;
  vcon_str supported[1];

  CHECK(vcon_check(NULL, old, strlen(old), &warnings, &error) == VCON_INVALID,
        "a vCon with no version");
  CHECK(warnings.data == NULL && warnings.len == 0, "a refusal has none");
  CHECK(strcmp(error.kind, "bad-version") == 0, error.kind);
  CHECK(strcmp(error.rule, "4.1.1-present") == 0, error.rule);
  CHECK(strcmp(error.at, "/vcon") == 0, error.at);

  memset(&opts, 0, sizeof opts);
  opts.size = sizeof opts;
  opts.allow = VCON_ALLOW_UNVERSIONED | VCON_ALLOW_UNLISTED_MEMBERS;
  opts.content_type = str("application/vcon");
  supported[0] = str("example");
  opts.supported = supported;
  opts.n_supported = 1;
  opts.max_inflated = 1024;
  CHECK(vcon_check(&opts, old, strlen(old), &warnings, &error) == VCON_OK,
        error.text);
  CHECK(warnings.len > 1 && warnings.data[0] == '[', "an array");
  vcon_free(&warnings);
}

static void makes_a_uuid(void) {
  char uuid[37];
  CHECK(vcon_make_uuid(0x01a07da8c2bb, 0x3e5, str("vcon.example.com"), uuid) ==
            VCON_OK,
        "made");
  CHECK(strcmp(uuid, "01a07da8-c2bb-83e5-b7dd-b0a177be8d34") == 0, uuid);
}

int main(int argc, char **argv) {
  CHECK(argc == 2, "usage: all <version>");
  CHECK(strcmp(vcon_version(), argv[1]) == 0, vcon_version());
  builds();
  refuses_a_bad_call();
  refuses_a_wrong_use();
  checks();
  makes_a_uuid();
  puts("all: ok");
  return 0;
}
