// Standalone reference-library benchmark. All key material lives in RAM.
#include <openssl/rand.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include "hss.h"
#include "hss_verify.h"

enum { LEVELS = 3, WARMUP = 10, SAMPLES = 201 };

static void check(bool ok, const char *operation) {
    if (!ok) {
        fprintf(stderr, "%s failed\n", operation);
        exit(EXIT_FAILURE);
    }
}

static bool random_bytes(void *out, size_t size) {
    return RAND_bytes(out, (int)size) == 1;
}

static uint64_t now_ns(void) {
    struct timespec t;
    check(clock_gettime(CLOCK_MONOTONIC, &t) == 0, "clock");
    return (uint64_t)t.tv_sec * 1000000000 + t.tv_nsec;
}

static int compare(const void *a, const void *b) {
    uint64_t x = *(const uint64_t *)a, y = *(const uint64_t *)b;
    return (x > y) - (x < y);
}

static void report(const char *name, const char *op, uint64_t times[]) {
    qsort(times + WARMUP, SAMPLES, sizeof(*times), compare);
    printf("%s,%s,%.1f,%.1f\n", name, op, times[WARMUP + 100] / 1e3,
           times[WARMUP + 190] / 1e3);
    fflush(stdout);
}

static uint32_t decode_index(const unsigned char *p) {
    return ((uint32_t)p[0] << 24) | ((uint32_t)p[1] << 16) | ((uint32_t)p[2] << 8) | p[3];
}

int main(int argc, char **argv) {
    bool rollover = argc == 3 && !strcmp(argv[2], "--rollover");
    check((argc == 2 || rollover) && (!strcmp(argv[1], "hss256") || !strcmp(argv[1], "hss192")),
          "usage: hss-bench hss256|hss192 [--rollover]");
    const char *name = argv[1];
    bool full = !strcmp(name, "hss256");
    param_set_t top = full ? LMS_SHA256_N32_H5 : LMS_SHA256_N24_H5;
    param_set_t child = full ? LMS_SHA256_N32_H15 : LMS_SHA256_N24_H15;
    param_set_t w8 = full ? LMOTS_SHA256_N32_W8 : LMOTS_SHA256_N24_W8;
    param_set_t trees[LEVELS] = {top, child, child}, ots[LEVELS] = {w8, w8, w8};
    size_t pk_len = hss_get_public_key_len(LEVELS, trees, ots);
    size_t sk_len = hss_get_private_key_len(LEVELS, trees, ots);
    size_t sig_len = hss_get_signature_len(LEVELS, trees, ots);
    unsigned char pk[HSS_MAX_PUBLIC_KEY_LEN], sk[HSS_MAX_PRIVATE_KEY_LEN], msg[417];
    unsigned char *sig = malloc(sig_len);
    check(sig && pk_len && sk_len && sig_len && pk_len <= sizeof(pk) && sk_len <= sizeof(sk), "sizes");
    memset(msg, 0x41, sizeof(msg));
    uint64_t times[WARMUP + SAMPLES];
    puts("scheme,operation,median_us,p95_us");
    for (int i = 0; i < WARMUP + SAMPLES; i++) {
        uint64_t start = now_ns();
        check(hss_generate_private_key(random_bytes, LEVELS, trees, ots, NULL, sk,
                                       pk, pk_len, NULL, 0, NULL), "keygen");
        times[i] = now_ns() - start;
    }
    report(name, "keygen", times);
    uint64_t start = now_ns();
    struct hss_working_key *key = hss_load_private_key(NULL, sk, 8 << 20, NULL, 0, NULL);
    check(key != NULL, "load");
    fprintf(stderr, "%s pk_bytes=%zu sk_bytes=%zu sig_bytes=%zu cold_load_s=%.3f\n",
            name, pk_len, sk_len, sig_len, (now_ns() - start) / 1e9);
    const size_t n = full ? 32 : 24, p = full ? 34 : 26;
    const size_t last = sig_len - (12 + n * (1 + p + 15));
    for (int i = 0; i < WARMUP + SAMPLES; i++) {
        start = now_ns();
        check(hss_generate_signature(key, NULL, sk, msg, sizeof(msg), sig, sig_len, NULL), "sign");
        times[i] = now_ns() - start;
        // The lowest tree starts at index zero. q precedes the last LMS signature.
        check(decode_index(sig + last) == (unsigned)i,
              "leaf index");
    }
    report(name, "sign", times);
    for (int i = 0; i < WARMUP + SAMPLES; i++) {
        start = now_ns();
        check(hss_validate_signature(pk, msg, sizeof(msg), sig, sig_len, NULL), "verify");
        times[i] = now_ns() - start;
    }
    report(name, "verify", times);
    msg[0] ^= 1;
    check(!hss_validate_signature(pk, msg, sizeof(msg), sig, sig_len, NULL), "reject altered message");
    if (rollover) {
        // Exercise contiguous signing through a real bottom-tree transition.
        const unsigned boundary = 1u << 15;
        const unsigned end = boundary + 1;
        const unsigned first = WARMUP + SAMPLES;
        uint64_t max_ns = 0, sum_ns = 0;
        for (unsigned i = first; i < end; i++) {
            start = now_ns();
            check(hss_generate_signature(key, NULL, sk, msg, sizeof(msg), sig, sig_len, NULL), "sign");
            uint64_t ns = now_ns() - start;
            max_ns = ns > max_ns ? ns : max_ns;
            sum_ns += ns;
            check(decode_index(sig + last) == i % boundary, "rollover leaf index");
            if (i == boundary - 1 || i == boundary) {
                check(hss_validate_signature(pk, msg, sizeof(msg), sig, sig_len, NULL), "rollover verify");
                fprintf(stderr, "%s index=%u sign_us=%.1f verified\n", name, i, ns / 1e3);
            }
        }
        fprintf(stderr, "%s sweep_n=%u mean_us=%.1f max_us=%.1f\n", name, end - first,
                sum_ns / 1e3 / (end - first), max_ns / 1e3);
    }
    hss_free_working_key(key);
    free(sig);
}
