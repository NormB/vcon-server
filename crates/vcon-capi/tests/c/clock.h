/* SPDX-License-Identifier: MIT OR Apache-2.0 */
/* SPDX-FileCopyrightText: The vcon-server contributors */
/*
 * One clock of time and sequence for every worker, in shared memory: the
 * milliseconds since 1970, and below them the 12 bits that vcon_make_uuid
 * takes. Each tick is above the one before, in whichever worker, so no uuid
 * comes twice, also when a worker is stopped between two steps, when more
 * than 4096 are made in a millisecond, or when the clock steps back. */
#ifndef CLOCK_H
#define CLOCK_H

#include <stdint.h>
#include <time.h>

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

#endif
