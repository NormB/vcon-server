/* SPDX-License-Identifier: MIT OR Apache-2.0 */
/* SPDX-FileCopyrightText: The vcon-server contributors */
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
