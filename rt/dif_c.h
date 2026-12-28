// c.int, c.long and c.size (spec R17), for programs with `use std.c`: like the other widths, but
// the C compiler knows the bits, not `dif`.
#define DIF_BITS(T) ((int)sizeof(T) * 8)
// A constant that this C compiler's T cannot hold ends the translation.
#define DIF_C_CONST(T, v) \
    ((T)((T)(v) + (T)(0 * sizeof(char[(uint64_t)(T)(v) == (uint64_t)(v) ? 1 : -1]))))
DIF_ARITH(c_int, int, DIF_BITS(int), INT_MIN, i)
DIF_ARITH(c_long, long, DIF_BITS(long), LONG_MIN, i)
DIF_ARITH(c_size, size_t, DIF_BITS(size_t), 0, u)

// They are not in the compiled runtime: every C file has its own.
#pragma push_macro("DIF_FN")
#undef DIF_FN
#define DIF_FN(T, name, args) static inline T name args
DIF_NUM_TY(c_int, int, int64_t, dif_put_i64)
DIF_NUM_TY(c_long, long, int64_t, dif_put_i64)
DIF_NUM_TY(c_size, size_t, uint64_t, dif_put_u64)

// The conversions of section 11 with the name of the type.
DIF_FN(int64_t, dif_c_conv_s, (int64_t v, int bits, bool sgn, const char *type, int l, int c)) {
    if (!dif_fits_s(v, bits, sgn)) dif_panicf(l, c, "%" PRId64 " does not fit in %s", v, type);
    return v;
}
DIF_FN(uint64_t, dif_c_conv_u, (uint64_t v, int bits, bool sgn, const char *type, int l, int c)) {
    if (!dif_fits_u(v, bits, sgn)) dif_panicf(l, c, "%" PRIu64 " does not fit in %s", v, type);
    return v;
}
DIF_FN(void, dif_c_check_f, (double x, int bits, bool sgn, const char *type, int l, int c)) {
    bool whole, fits = dif_f2i_ok(x, bits, sgn, &whole);
    if (fits && whole) return;
    dif_buf b = dif_buf_new();
    dif_put_f64(&b, x);
    dif_put_c(&b, whole ? " does not fit in " : " is not an exact ");
    dif_put_c(&b, type);
    dif_panic_buf(&b, l, c);
}
DIF_FN(int64_t, dif_c_f2s, (double x, int bits, bool sgn, const char *type, int l, int c)) {
    dif_c_check_f(x, bits, sgn, type, l, c);
    return (int64_t)x;
}
DIF_FN(uint64_t, dif_c_f2u, (double x, int bits, bool sgn, const char *type, int l, int c)) {
    dif_c_check_f(x, bits, sgn, type, l, c);
    return (uint64_t)x;
}
#pragma pop_macro("DIF_FN")
