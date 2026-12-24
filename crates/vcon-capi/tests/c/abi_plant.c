/* SPDX-License-Identifier: MIT OR Apache-2.0 */
/* SPDX-FileCopyrightText: The vcon-server contributors */
/*
 * A stand-in for libvcon with one change for each macro, whose verdict
 * scripts/libvcon.sh abi knows. */
#include <stddef.h>
#include <stdint.h>

typedef struct vcon_party {
  const char *sip;
#ifdef GROWN_PARTY
  const char *mailto;
#endif
} vcon_party;

typedef struct vcon_call {
  size_t size;
#ifdef MOVED_MEMBER
  int64_t start_ms;
  int64_t created_ms;
#else
  int64_t created_ms;
  int64_t start_ms;
#endif
  const vcon_party *parties;
  int gzip;
#ifdef GROWN_CALL
  const char *call_id;
#endif
#ifdef GROWN_IN_PADDING
  int masked;
#endif
} vcon_call;

int vcon_build(const vcon_call *call) {
  return call->parties != NULL;
}

#ifdef WIDER_ARGUMENT
int vcon_make_uuid(uint32_t seq) {
#else
int vcon_make_uuid(uint16_t seq) {
#endif
  return seq != 0;
}

#ifndef NO_FUNCTION
const char *vcon_version(void) {
  return "plant";
}
#endif

#ifdef ADDED_FUNCTION
int vcon_added(void) {
  return 0;
}
#endif
