#ifndef DIF_TCC_H
#define DIF_TCC_H
// Replacements for builtins of gcc and clang that tcc lacks; dif_rt.h uses them for tcc only.
// The checks follow the builtins where both operands have the type of the result, as everywhere in
// the runtime. The bits are computed in uint64_t, whose overflow is defined; a signed operand
// arrives there with its sign.
#define DIF_TCC_SIGNED(r) ((__typeof__(*(r)))-1 < 0)
// The result lost bits in a type narrower than 64 bits.
#define DIF_TCC_CUT(r, w) (sizeof *(r) < 8 && (DIF_TCC_SIGNED(r) ? (int64_t)*(r) != (int64_t)(w) : (uint64_t)*(r) != (w)))

#define dif_tcc_add(a, b, r) ({                                                     \
    uint64_t a_ = (a), b_ = (b), w_ = a_ + b_;                                      \
    *(r) = (__typeof__(*(r)))w_;                                                    \
    (DIF_TCC_SIGNED(r) ? ((a_ ^ w_) & (b_ ^ w_)) >> 63 != 0 : w_ < a_) || DIF_TCC_CUT(r, w_); })

#define dif_tcc_sub(a, b, r) ({                                                     \
    uint64_t a_ = (a), b_ = (b), w_ = a_ - b_;                                      \
    *(r) = (__typeof__(*(r)))w_;                                                    \
    (DIF_TCC_SIGNED(r) ? ((a_ ^ b_) & (a_ ^ w_)) >> 63 != 0 : a_ < b_) || DIF_TCC_CUT(r, w_); })

#define dif_tcc_mul(a, b, r) ({                                                     \
    uint64_t a_ = (a), b_ = (b), w_ = a_ * b_;                                      \
    *(r) = (__typeof__(*(r)))w_;                                                    \
    sizeof *(r) < 8 ? DIF_TCC_CUT(r, w_)                                            \
    : DIF_TCC_SIGNED(r) ? dif_tcc_mul_lost_i((int64_t)a_, (int64_t)b_, (int64_t)w_) \
                        : dif_tcc_mul_lost_u(a_, b_, w_); })

// Is w, the low 64 bits of a * b, another number than a * b? Operands of 32 bits need no division.
static inline bool dif_tcc_mul_lost_i(int64_t a, int64_t b, int64_t w) {
    if (a == (int32_t)a && b == (int32_t)b) return false;
    if (a == -1) return b == INT64_MIN; // INT64_MIN / -1 is undefined
    return a != 0 && w / a != b;
}
static inline bool dif_tcc_mul_lost_u(uint64_t a, uint64_t b, uint64_t w) {
    if ((a | b) >> 32 == 0) return false;
    return a != 0 && w / a != b;
}

// The number of zero bits above the highest one; x is not 0.
static inline int dif_tcc_clzll(uint64_t x) {
    int n = 0;
    for (; x >> 63 == 0; x <<= 1) n++;
    return n;
}
#endif
