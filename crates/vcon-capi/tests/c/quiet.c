/* SPDX-License-Identifier: MIT OR Apache-2.0 */
/* SPDX-FileCopyrightText: The vcon-server contributors */
/*
 * Builds and checks between two getppid calls, which strace shows and the
 * library never makes: scripts/libvcon.sh quiet refuses any call to the
 * system between them that is not about memory. The first use of the
 * library is among them. */
#define _GNU_SOURCE
#include "common.h"

#include <unistd.h>

int main(void) {
  static const char bad[] = "{\"vcon\":\"0.5.0\",\"parties\":[]}";
  vcon_party parties[2];
  vcon_call call;
  vcon_error error = an_error();
  vcon_buf out, warnings;
  char uuid[37];
  int i, failed = 0;
  /* The C library's own first allocation, which asks for a random number;
   * volatile, or the compiler leaves it out. */
  void *volatile first = malloc(1);

  free(first);
  two_parties(parties);
  call = a_call(parties, 2);
  (void)getppid();
  for (i = 0; i < 1000; i++) {
    call.gzip = i % 2;
    failed |= vcon_make_uuid((uint64_t)i, 0, str("example.com"), uuid);
    failed |= vcon_build(&call, &out, &error);
    failed |= vcon_check(NULL, out.data, out.len, &warnings, &error);
    vcon_free(&warnings);
    vcon_free(&out);
    failed |= vcon_check(NULL, bad, strlen(bad), NULL, &error) != VCON_INVALID;
  }
  (void)getppid();
  CHECK(!failed, "each call had its result");
  puts("quiet: ok");
  return 0;
}
