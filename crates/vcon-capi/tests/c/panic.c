/* SPDX-License-Identifier: MIT OR Apache-2.0 */
/* SPDX-FileCopyrightText: The vcon-server contributors */
/*
 * A panic in the library is VCON_INTERNAL, and the next call is served.
 * Linked with the build of `scripts/libvcon.sh panic` alone. */
#include "common.h"

#ifdef __cplusplus
extern "C"
#endif
void vcon_test_panic_next(void);

int main(void) {
  vcon_party parties[2];
  vcon_call call;
  vcon_error error = an_error();
  vcon_buf out;
  char uuid[37];

  two_parties(parties);
  call = a_call(parties, 2);
  vcon_test_panic_next();
  CHECK(vcon_build(&call, &out, &error) == VCON_INTERNAL, "vcon_build");
  CHECK(out.data == NULL && out.len == 0, "no buffer");
  CHECK(strcmp(error.kind, "internal") == 0, error.kind);
  CHECK(vcon_build(&call, &out, &error) == VCON_OK, "the next one");

  vcon_test_panic_next();
  CHECK(vcon_check(NULL, out.data, out.len, NULL, NULL) == VCON_INTERNAL,
        "vcon_check");
  CHECK(vcon_check(NULL, out.data, out.len, NULL, NULL) == VCON_OK,
        "the next one");
  vcon_free(&out);

  vcon_test_panic_next();
  CHECK(vcon_make_uuid(1, 0, str("example.com"), uuid) == VCON_INTERNAL,
        "vcon_make_uuid");
  CHECK(uuid[0] == '\0', "no uuid");
  CHECK(vcon_make_uuid(1, 0, str("example.com"), uuid) == VCON_OK,
        "the next one");
  puts("panic: ok");
  return 0;
}
