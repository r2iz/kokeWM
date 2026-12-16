// SPDX-License-Identifier: GPL-3.0-or-later
// Compares ways to copy one 4K ARGB8888 frame (33,177,600 bytes) out of this process's
// memory: pread of /proc/self/mem, process_vm_readv (self), and memcpy. Median of 50.
#define _GNU_SOURCE
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/uio.h>
#include <time.h>
#include <unistd.h>
#define LEN (3840UL * 2160 * 4)
#define N 50
static double now(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec + t.tv_nsec / 1e9; }
static int cmp(const void *a, const void *b) { double x = *(double *)a, y = *(double *)b; return (x > y) - (x < y); }
static void report(const char *what, double *t) {
  qsort(t, N, sizeof *t, cmp);
  printf("%-44s %6.2f GB/s, %7.3f ms a read (median of %d)\n", what, LEN / t[N / 2] / 1e9, t[N / 2] * 1e3, N);
}
int main(void) {
  // The pool: a shared mapping, like a client's wl_shm pool (memfd).
  int memfd = memfd_create("pool", 0);
  ftruncate(memfd, LEN);
  unsigned char *pool = getenv("PRIVATE") ? malloc(LEN) : mmap(NULL, LEN, PROT_READ | PROT_WRITE, MAP_SHARED, memfd, 0);
  for (size_t i = 0; i < LEN; i++) pool[i] = (unsigned char)(i * 31);
  unsigned char *reused = malloc(LEN);
  memset(reused, 1, LEN);
  int mem = open("/proc/self/mem", O_RDONLY);
  double t[N];
  for (int fresh = 1; fresh >= 0; fresh--) {
    const char *into = fresh ? "new buffer" : "reused buffer";
    char name[64];
    for (int i = 0; i < N; i++) {
      unsigned char *dst = fresh ? malloc(LEN) : reused;
      double a = now();
      if (pread(mem, dst, LEN, (off_t)(uintptr_t)pool) != (ssize_t)LEN) { perror("pread"); return 1; }
      t[i] = now() - a;
      if (fresh) free(dst);
    }
    snprintf(name, sizeof name, "/proc/self/mem pread, %s", into); report(name, t);
    for (int i = 0; i < N; i++) {
      unsigned char *dst = fresh ? malloc(LEN) : reused;
      struct iovec l = {dst, LEN}, r = {pool, LEN};
      double a = now();
      if (process_vm_readv(getpid(), &l, 1, &r, 1, 0) != (ssize_t)LEN) { perror("process_vm_readv"); return 1; }
      t[i] = now() - a;
      if (fresh) free(dst);
    }
    snprintf(name, sizeof name, "process_vm_readv, %s", into); report(name, t);
    for (int i = 0; i < N; i++) {
      unsigned char *dst = fresh ? malloc(LEN) : reused;
      double a = now();
      memcpy(dst, pool, LEN);
      t[i] = now() - a;
      if (fresh) free(dst);
    }
    snprintf(name, sizeof name, "memcpy, %s", into); report(name, t);
  }
  return 0;
}
