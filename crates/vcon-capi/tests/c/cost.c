/* SPDX-License-Identifier: MIT OR Apache-2.0 */
/* SPDX-FileCopyrightText: The vcon-server contributors */
/*
 * What a call costs the worker that makes it: the build of a 2 KiB vCon, and
 * the check of that one and of one of 1 MiB. Prints the median and the
 * longest of each, in microseconds of processor time. */
#define _GNU_SOURCE
#include "common.h"

#include <time.h>

enum { RUNS = 2000, LARGE_RUNS = 200 };

static double cpu_us(void) {
  struct timespec now;
  clock_gettime(CLOCK_THREAD_CPUTIME_ID, &now);
  return (double)now.tv_sec * 1e6 + (double)now.tv_nsec / 1e3;
}

static int by_value(const void *a, const void *b) {
  double x = *(const double *)a, y = *(const double *)b;
  return (x > y) - (x < y);
}

static void report(const char *what, size_t bytes, double *us, int n) {
  qsort(us, (size_t)n, sizeof us[0], by_value);
  printf("%-14s %8zu bytes  median %8.1f us  longest %8.1f us  of %d\n", what,
         bytes, us[n / 2], us[n - 1], n);
}

/* A call whose vCon has about `bytes` bytes: its subject is that long. */
static vcon_buf sized(size_t bytes, int runs, const char *what) {
  static double us[RUNS];
  vcon_party parties[2];
  vcon_call call;
  vcon_error error = an_error();
  vcon_buf out;
  char *subject = (char *)malloc(bytes);
  int i;

  CHECK(subject != NULL, "memory");
  memset(subject, 'a', bytes);
  two_parties(parties);
  call = a_call(parties, 2);
  call.subject.s = subject;
  call.subject.len = bytes - 336;
  for (i = 0;; i++) {
    double start = cpu_us();
    CHECK(vcon_build(&call, &out, &error) == VCON_OK, error.text);
    us[i] = cpu_us() - start;
    if (i == runs - 1) break;
    vcon_free(&out);
  }
  report(what, out.len, us, runs);
  free(subject);
  return out;
}

/* A vCon of about `bytes` bytes with a dialog of text for each 600. */
static vcon_buf many_dialogs(size_t bytes) {
  static const char head[] =
      "{\"vcon\":\"0.5.0\",\"uuid\":\"01a07da8-c2bb-83e5-b9a2-279e0d16bc46\","
      "\"created_at\":\"2026-10-23T12:00:00Z\",\"parties\":[{\"tel\":"
      "\"tel:+12025550142\"}],\"sessions\":[{\"parties\":[0]}],\"dialog\":[";
  static const char dialog[] =
      "{\"type\":\"text\",\"start\":\"2026-10-23T12:00:00Z\",\"parties\":0,"
      "\"mediatype\":\"text/plain\",\"encoding\":\"none\",\"body\":\"%0460d\"}";
  vcon_buf out;
  size_t len = strlen(head);
  out.data = (char *)malloc(bytes + 1024);
  CHECK(out.data != NULL, "memory");
  memcpy(out.data, head, len);
  while (len < bytes) {
    if (out.data[len - 1] == '}') out.data[len++] = ',';
    len += (size_t)sprintf(out.data + len, dialog, 0);
  }
  memcpy(out.data + len, "]}", 2);
  out.len = len + 2;
  return out;
}

static void check(vcon_buf body, int runs, const char *what) {
  static double us[RUNS];
  vcon_error error = an_error();
  int i;
  for (i = 0; i < runs; i++) {
    double start = cpu_us();
    CHECK(vcon_check(NULL, body.data, body.len, NULL, &error) == VCON_OK,
          error.text);
    us[i] = cpu_us() - start;
  }
  report(what, body.len, us, runs);
}

int main(void) {
  vcon_buf small = sized(2048, RUNS, "build");
  vcon_buf large = sized(1 << 20, LARGE_RUNS, "build");
  vcon_buf many = many_dialogs(1 << 20);
  check(small, RUNS, "check");
  check(large, LARGE_RUNS, "check, 1 text");
  check(many, LARGE_RUNS, "check, dialogs");
  vcon_free(&small);
  vcon_free(&large);
  free(many.data);
  return 0;
}
