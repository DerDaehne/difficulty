// The checked arithmetic for tcc gives the same results as the builtins of gcc and clang: for all
// types of the language, every pair of values near the limits and random pairs.
#include "t.h"
#include "dif_tcc.h"

static uint64_t seed = 1;
static uint64_t next_random(void) { // splitmix64
    uint64_t x = seed += UINT64_C(0x9e3779b97f4a7c15);
    x = (x ^ x >> 30) * UINT64_C(0xbf58476d1ce4e5b9);
    x = (x ^ x >> 27) * UINT64_C(0x94d049bb133111eb);
    return x ^ x >> 31;
}
// Random values of every length: products near the limit are as frequent as far ones.
static uint64_t next_operand(void) {
    int shift = (int)(next_random() & 63);
    uint64_t x = next_random() >> shift;
    return next_random() & 1 ? x : -x;
}

// One number for all results so far. tcc has no builtins to compare with, so it compares this.
static uint64_t sum;
static void add_to_sum(bool over, uint64_t result) { sum = (sum ^ result ^ (over ? 1 : 0)) * UINT64_C(0x100000001b3) + 7; }

#ifdef __TINYC__
#define SAME_AS_BUILTIN(OP, T, a, b, over, got)
#else
#define SAME_AS_BUILTIN(OP, T, a, b, over, got)                       \
    do {                                                              \
        T wanted;                                                     \
        bool wanted_over = __builtin_##OP##_overflow(a, b, &wanted);  \
        CHECK(over == wanted_over && got == wanted);                  \
    } while (0)
#endif
#define COMPARE(OP, T, a, b)                                          \
    do {                                                              \
        T got;                                                        \
        bool over = dif_tcc_##OP(a, b, &got);                         \
        add_to_sum(over, (uint64_t)got);                              \
        SAME_AS_BUILTIN(OP, T, a, b, over, got);                      \
    } while (0)

#define RANDOM_PAIRS 200000
#define TEST_TYPE(NAME, T, MIN, MAX)                                  \
    static void pair_##NAME(T a, T b) {                               \
        COMPARE(add, T, a, b);                                        \
        COMPARE(sub, T, a, b);                                        \
        COMPARE(mul, T, a, b);                                        \
    }                                                                 \
    static void test_##NAME(void) {                                   \
        const uint64_t middle[] = {0, (uint64_t)MIN, (uint64_t)MAX, (uint64_t)(MIN / 2), (uint64_t)(MAX / 2), \
                                   UINT64_C(1) << 31, UINT64_C(1) << 32, UINT64_C(3037000500)}; \
        const int count = 8 * 7;                                      \
        for (int i = 0; i < count * count; i++) {                     \
            int x = i / count, y = i % count;                         \
            pair_##NAME((T)(middle[x / 7] + (uint64_t)(x % 7) - 3), (T)(middle[y / 7] + (uint64_t)(y % 7) - 3)); \
        }                                                             \
        for (int i = 0; i < RANDOM_PAIRS; i++) {                      \
            T a = (T)next_operand(), b = (T)next_operand();           \
            pair_##NAME(a, b);                                        \
        }                                                             \
    }
TEST_TYPE(i8, int8_t, INT8_MIN, INT8_MAX)
TEST_TYPE(i16, int16_t, INT16_MIN, INT16_MAX)
TEST_TYPE(i32, int32_t, INT32_MIN, INT32_MAX)
TEST_TYPE(i64, int64_t, INT64_MIN, INT64_MAX)
TEST_TYPE(u8, uint8_t, 0, UINT8_MAX)
TEST_TYPE(u16, uint16_t, 0, UINT16_MAX)
TEST_TYPE(u32, uint32_t, 0, UINT32_MAX)
TEST_TYPE(u64, uint64_t, 0, UINT64_MAX)
TEST_TYPE(c_int, int, INT_MIN, INT_MAX)
TEST_TYPE(c_long, long, LONG_MIN, LONG_MAX)
TEST_TYPE(c_size, size_t, 0, SIZE_MAX)

static void test_every_pair_of_8_bits(void) {
    for (int i = 0; i < 256 * 256; i++) {
        pair_i8((int8_t)(i >> 8), (int8_t)(i & 255));
        pair_u8((uint8_t)(i >> 8), (uint8_t)(i & 255));
    }
}

static void test_clzll(void) {
    for (int n = 0; n < 64; n++) {
        CHECK(dif_tcc_clzll(UINT64_C(1) << 63 >> n) == n);
        CHECK(dif_tcc_clzll(UINT64_MAX >> n) == n);
    }
}

int main(void) {
    test_i8();
    test_i16();
    test_i32();
    test_i64();
    test_u8();
    test_u16();
    test_u32();
    test_u64();
    test_c_int();
    test_c_long();
    test_c_size();
    test_every_pair_of_8_bits();
    test_clzll();
    if (sizeof(long) == 8 && sizeof(size_t) == 8 && sum != UINT64_C(6330887434586440398)) {
        fprintf(stderr, "checked.c: the sum is %" PRIu64 "\n", sum);
        t_fail++;
    }
    T_DONE();
}
