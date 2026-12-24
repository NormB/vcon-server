/* SPDX-License-Identifier: MIT OR Apache-2.0 */
/* SPDX-FileCopyrightText: The vcon-server contributors */
/*
 * What the C tests share. Each is compiled as C11 and as C++. */
#ifndef COMMON_H
#define COMMON_H

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include <vcon.h>

/* Ends the program when `what` does not hold, with the reason. */
#define CHECK(what, why)                                                   \
  do {                                                                     \
    if (!(what)) {                                                         \
      fprintf(stderr, "%s:%d: %s: %s\n", __FILE__, __LINE__, #what, why);  \
      exit(1);                                                             \
    }                                                                      \
  } while (0)

static inline vcon_str str(const char *text) {
  vcon_str out;
  out.s = text;
  out.len = text ? strlen(text) : 0;
  return out;
}

/* Two parties; the memory of a test's own. */
static inline void two_parties(vcon_party parties[2]) {
  memset(parties, 0, 2 * sizeof parties[0]);
  parties[0].sip = str("sip:alice@example.com");
  parties[0].name = str("Alice");
  parties[1].tel = str("tel:+12025550142");
}

/* An answered call of 42.5 s. */
static inline vcon_call a_call(const vcon_party *parties, size_t n) {
  vcon_call call;
  memset(&call, 0, sizeof call);
  call.size = sizeof call;
  call.uuid = str("01a07da8-c2bb-83e5-b9a2-279e0d16bc46");
  call.created_ms = 1792843260000;
  call.start_ms = 1792843200250;
  call.duration_ms = 42500;
  call.parties = parties;
  call.n_parties = n;
  return call;
}

static inline vcon_error an_error(void) {
  vcon_error error;
  memset(&error, 0, sizeof error);
  error.size = sizeof error;
  return error;
}

#endif
