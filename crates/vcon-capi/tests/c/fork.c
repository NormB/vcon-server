/* SPDX-License-Identifier: MIT OR Apache-2.0 */
/* SPDX-FileCopyrightText: The vcon-server contributors */
/*
 * The library in a program that forks: 64 children build 10,000 vCons each,
 * with uuids from one clock in shared memory. Every vCon passes vcon_check
 * and no uuid comes twice. `fork parent` calls the library before it forks,
 * `fork child` only after. */
#define _GNU_SOURCE
#include "common.h"

#include <sys/mman.h>
#include <sys/wait.h>
#include <unistd.h>

#include "clock.h"

enum { CHILDREN = 64, BUILDS = 10000 };

typedef struct {
  uint64_t last;
  char uuids[CHILDREN * BUILDS][37];
} shared;

static void build_one(uint64_t *last, char uuid[37]) {
  vcon_party parties[2];
  vcon_call call;
  vcon_error error = an_error();
  vcon_buf out;
  uint64_t tick = next_tick(last);

  CHECK(vcon_make_uuid(tick >> 12, (uint16_t)(tick & 0xfff),
                       str("vcon.example.com"), uuid) == VCON_OK,
        "a uuid");
  two_parties(parties);
  call = a_call(parties, 2);
  call.uuid = str(uuid);
  CHECK(vcon_build(&call, &out, &error) == VCON_OK, error.text);
  CHECK(vcon_check(NULL, out.data, out.len, NULL, &error) == VCON_OK, error.text);
  vcon_free(&out);
}

static int by_text(const void *a, const void *b) {
  return memcmp(a, b, 37);
}

int main(int argc, char **argv) {
  shared *all;
  int child, i, status;

  CHECK(argc == 2, "usage: fork parent|child");
  all = (shared *)mmap(NULL, sizeof *all, PROT_READ | PROT_WRITE,
                       MAP_SHARED | MAP_ANONYMOUS, -1, 0);
  CHECK(all != MAP_FAILED, "shared memory");
  if (strcmp(argv[1], "parent") == 0) {
    char uuid[37];
    build_one(&all->last, uuid);
  }
  for (child = 0; child < CHILDREN; child++) {
    pid_t pid = fork();
    CHECK(pid >= 0, "fork");
    if (pid == 0) {
      for (i = 0; i < BUILDS; i++)
        build_one(&all->last, all->uuids[child * BUILDS + i]);
      _exit(0);
    }
  }
  for (child = 0; child < CHILDREN; child++) {
    CHECK(wait(&status) > 0, "wait");
    CHECK(WIFEXITED(status) && WEXITSTATUS(status) == 0, "a child failed");
  }
  qsort(all->uuids, CHILDREN * BUILDS, 37, by_text);
  CHECK(all->uuids[0][0] != '\0', "every child wrote its uuids");
  for (i = 1; i < CHILDREN * BUILDS; i++)
    CHECK(memcmp(all->uuids[i - 1], all->uuids[i], 37) != 0, all->uuids[i]);
  printf("fork %s: %d vCons, no uuid twice\n", argv[1], CHILDREN * BUILDS);
  return 0;
}
