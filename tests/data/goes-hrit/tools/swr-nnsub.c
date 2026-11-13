// SPDX-License-Identifier: GPL-3.0-or-later
//
// Subscribes to a nanomsg publisher of goesrecv (Goestools) and appends every message to a file,
// unchanged. Used only to record the reference outputs of the GOES HRIT data sets (task 077):
// soft bits (one int8 per bit), VCDUs (892 octets per message) and the JSON statistics (one object
// per message; a newline is added after each message with --lines). Stops on SIGINT or SIGTERM and
// prints the message and octet counts.
//
//   swr-nnsub [--lines] <url> <out-file>

#include <signal.h>
#include <stdio.h>
#include <string.h>

#include <nanomsg/nn.h>
#include <nanomsg/pubsub.h>

static volatile sig_atomic_t stop = 0;
static void on_signal(int sig) { (void) sig; stop = 1; }

int main(int argc, char** argv) {
  int lines = 0, a = 1;
  if (argc > 1 && strcmp(argv[1], "--lines") == 0) { lines = 1; a = 2; }
  if (argc - a != 2) {
    fprintf(stderr, "usage: %s [--lines] <url> <out-file>\n", argv[0]);
    return 2;
  }
  int fd = nn_socket(AF_SP, NN_SUB);
  int size = 64 * 1024 * 1024;
  int timeout = 200;
  if (fd < 0 || nn_setsockopt(fd, NN_SOL_SOCKET, NN_RCVBUF, &size, sizeof(size)) < 0 ||
      nn_setsockopt(fd, NN_SOL_SOCKET, NN_RCVTIMEO, &timeout, sizeof(timeout)) < 0 ||
      nn_setsockopt(fd, NN_SUB, NN_SUB_SUBSCRIBE, "", 0) < 0 || nn_connect(fd, argv[a]) < 0) {
    fprintf(stderr, "nanomsg: %s\n", nn_strerror(nn_errno()));
    return 1;
  }
  FILE* out = fopen(argv[a + 1], "wb");
  if (!out) { perror(argv[a + 1]); return 1; }
  signal(SIGINT, on_signal);
  signal(SIGTERM, on_signal);
  unsigned long long messages = 0, octets = 0;
  while (!stop) {
    void* buf = NULL;
    int n = nn_recv(fd, &buf, NN_MSG, 0);
    if (n < 0) {
      if (nn_errno() == ETIMEDOUT || nn_errno() == EINTR) continue;
      fprintf(stderr, "nn_recv: %s\n", nn_strerror(nn_errno()));
      break;
    }
    fwrite(buf, 1, (size_t) n, out);
    if (lines) fputc('\n', out);
    nn_freemsg(buf);
    messages++;
    octets += (unsigned long long) n;
  }
  fclose(out);
  nn_close(fd);
  printf("%s messages=%llu octets=%llu\n", argv[a + 1], messages, octets);
  return 0;
}
