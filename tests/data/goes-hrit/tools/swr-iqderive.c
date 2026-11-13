// SPDX-License-Identifier: GPL-3.0-or-later
//
// Derived IQ recordings for the GOES HRIT reference data sets (task 077). Deterministic: the same
// input, arguments and seed give the same bytes (xorshift64* generator, Box-Muller transform in
// double precision, round half away from zero, saturation to int16). log/sin/cos come from the C
// library, so the bytes are guaranteed only with the library recorded in the manifest; the SHA-256
// there tells whether a regenerated file is identical.
//
//   swr-iqderive awgn <in.cs16> <out.cs16> <first_sample> <samples> <sigma> <seed>
//       Copies <samples> complex samples starting at <first_sample> and adds independent Gaussian
//       noise of standard deviation <sigma> (in input units) to I and to Q.

#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define BLOCK 16384

static uint64_t state;

static uint64_t next_u64(void) {
  state ^= state >> 12;
  state ^= state << 25;
  state ^= state >> 27;
  return state * 0x2545F4914F6CDD1DULL;
}

// Uniform in (0, 1]: never 0, so log() is finite.
static double uniform(void) { return ((next_u64() >> 11) + 1) * (1.0 / 9007199254740992.0); }

static int16_t saturate(double v, uint64_t* clipped) {
  double r = v < 0 ? -floor(-v + 0.5) : floor(v + 0.5);
  if (r > 32767) { (*clipped)++; return 32767; }
  if (r < -32768) { (*clipped)++; return -32768; }
  return (int16_t) r;
}

int main(int argc, char** argv) {
  if (argc != 8 || strcmp(argv[1], "awgn") != 0) {
    fprintf(stderr, "usage: %s awgn <in.cs16> <out.cs16> <first_sample> <samples> <sigma> <seed>\n",
            argv[0]);
    return 2;
  }
  FILE* in = fopen(argv[2], "rb");
  FILE* out = fopen(argv[3], "wb");
  if (!in || !out) { perror("open"); return 1; }
  long long first = atoll(argv[4]);
  long long total = atoll(argv[5]);
  double sigma = atof(argv[6]);
  state = strtoull(argv[7], NULL, 10);
  if (state == 0) state = 1;
  if (fseek(in, first * 4, SEEK_SET) != 0) { perror("seek"); return 1; }

  static int16_t buf[BLOCK * 2];
  long long done = 0;
  uint64_t clipped = 0;
  while (done < total) {
    size_t want = (size_t) ((total - done) < BLOCK ? (total - done) : BLOCK);
    size_t got = fread(buf, 4, want, in);
    if (got == 0) break;
    for (size_t i = 0; i < got * 2; i += 2) {
      double u1 = uniform(), u2 = uniform();
      double r = sigma * sqrt(-2.0 * log(u1));
      buf[i] = saturate(buf[i] + r * cos(2 * M_PI * u2), &clipped);
      buf[i + 1] = saturate(buf[i + 1] + r * sin(2 * M_PI * u2), &clipped);
    }
    fwrite(buf, 4, got, out);
    done += (long long) got;
  }
  fclose(in);
  fclose(out);
  printf("samples=%lld clipped_values=%llu\n", done, (unsigned long long) clipped);
  return done == total ? 0 : 1;
}
