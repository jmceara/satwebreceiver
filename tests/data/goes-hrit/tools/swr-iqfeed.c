// SPDX-License-Identifier: GPL-3.0-or-later
//
// Feeds a ci16_le IQ recording to the nanomsg sample source of goesrecv (Goestools), which expects
// interleaved signed 8-bit I/Q (it divides each value by 127). Used only to produce the reference
// results of the GOES HRIT data sets (task 077); not part of the application build.
//
//   swr-iqfeed stats <file.cs16> <scale>
//       Prints sample count, peak, RMS and how many values would clip at <scale>.
//   swr-iqfeed send <file.cs16> <url> <sample_rate> <scale> <speed>
//       Binds a nanomsg PUB socket at <url>, waits 2 s for the subscriber, then sends the samples
//       converted with out = clamp(round(in * scale), -127, 127), in blocks of 16 384 samples,
//       paced at <speed> times real time. Prints the number of samples sent.
//
// Build (in the Goestools build tree): see build-and-run.sh.

#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#include <nanomsg/nn.h>
#include <nanomsg/pubsub.h>

#define BLOCK 16384

static double now_s(void) {
  struct timespec ts;
  clock_gettime(CLOCK_MONOTONIC, &ts);
  return ts.tv_sec + ts.tv_nsec / 1e9;
}

static int8_t convert(int16_t v, double scale, uint64_t* clipped) {
  long r = lround(v * scale);
  if (r > 127) { (*clipped)++; return 127; }
  if (r < -127) { (*clipped)++; return -127; }
  return (int8_t) r;
}

static int do_stats(const char* path, double scale) {
  FILE* f = fopen(path, "rb");
  if (!f) { perror(path); return 1; }
  static int16_t in[BLOCK * 2];
  uint64_t n = 0, clipped = 0;
  double sum2 = 0, sumi = 0, sumq = 0;
  int peak = 0;
  size_t got;
  while ((got = fread(in, sizeof(int16_t), BLOCK * 2, f)) > 0) {
    for (size_t i = 0; i < got; i++) {
      int a = abs(in[i]);
      if (a > peak) peak = a;
      sum2 += (double) in[i] * in[i];
      if (i & 1) sumq += in[i]; else sumi += in[i];
      convert(in[i], scale, &clipped);
    }
    n += got / 2;
  }
  fclose(f);
  printf("samples=%llu peak=%d rms=%.2f mean_i=%.3f mean_q=%.3f clipped_values=%llu (%.6f %%)\n",
         (unsigned long long) n, peak, sqrt(sum2 / (2.0 * n)), sumi / n, sumq / n,
         (unsigned long long) clipped, 100.0 * clipped / (2.0 * n));
  return 0;
}

static int do_send(const char* path, const char* url, double rate, double scale, double speed) {
  FILE* f = fopen(path, "rb");
  if (!f) { perror(path); return 1; }
  int fd = nn_socket(AF_SP, NN_PUB);
  int sndbuf = 16 * 1024 * 1024;
  if (fd < 0 || nn_setsockopt(fd, NN_SOL_SOCKET, NN_SNDBUF, &sndbuf, sizeof(sndbuf)) < 0 ||
      nn_bind(fd, url) < 0) {
    fprintf(stderr, "nanomsg: %s\n", nn_strerror(nn_errno()));
    return 1;
  }
  struct timespec wait = {2, 0};
  nanosleep(&wait, NULL);

  static int16_t in[BLOCK * 2];
  static int8_t out[BLOCK * 2];
  uint64_t sent = 0, clipped = 0;
  double start = now_s();
  size_t got;
  while ((got = fread(in, sizeof(int16_t), BLOCK * 2, f)) > 0) {
    size_t samples = (got / 2) & ~(size_t) 3;  // goesrecv asserts a multiple of 4 samples
    if (samples == 0) break;
    for (size_t i = 0; i < samples * 2; i++) out[i] = convert(in[i], scale, &clipped);
    if (nn_send(fd, out, samples * 2, 0) < 0) {
      fprintf(stderr, "nn_send: %s\n", nn_strerror(nn_errno()));
      return 1;
    }
    sent += samples;
    double due = start + sent / (rate * speed);
    double delay = due - now_s();
    if (delay > 0) {
      struct timespec ts = {(time_t) delay, (long) ((delay - (time_t) delay) * 1e9)};
      nanosleep(&ts, NULL);
    }
  }
  fclose(f);
  struct timespec linger = {1, 0};
  nanosleep(&linger, NULL);
  nn_close(fd);
  printf("sent_samples=%llu clipped_values=%llu elapsed_s=%.1f\n", (unsigned long long) sent,
         (unsigned long long) clipped, now_s() - start);
  return 0;
}

int main(int argc, char** argv) {
  if (argc == 4 && strcmp(argv[1], "stats") == 0) return do_stats(argv[2], atof(argv[3]));
  if (argc == 7 && strcmp(argv[1], "send") == 0)
    return do_send(argv[2], argv[3], atof(argv[4]), atof(argv[5]), atof(argv[6]));
  fprintf(stderr,
          "usage: %s stats <file.cs16> <scale>\n"
          "       %s send <file.cs16> <url> <sample_rate> <scale> <speed>\n",
          argv[0], argv[0]);
  return 2;
}
