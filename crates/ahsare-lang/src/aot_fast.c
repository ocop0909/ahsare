
/* ---------------------------------------------------------------- inline operations
 *
 * The compiler emits these where it knows how a value is held, or where the usual case of an
 * operation is short enough to stand in the generated code. Each one gives exactly what the
 * runtime function named beside it gives: a scalar form repeats that function's branch for
 * its kinds of operand, and an `ahs_q_` form tries the common kinds and hands every other
 * case, errors included, to the runtime function itself. */

#define AHS_INLINE static inline __attribute__((always_inline, unused))
#define AHS_RARE(x) __builtin_expect(!!(x), 0)

/* `ahs_retain`, `ahs_release` and `ahs_store`: nothing to count for a number, a Bool or Unit. */
AHS_INLINE AV ahs_q_retain(AV v) {
    if (v.tag >= AT_STR && *v.u.rc < AHS_IMMORTAL) (*v.u.rc)++;
    return v;
}
AHS_INLINE void ahs_q_release(AV v) {
    if (v.tag >= AT_STR && *v.u.rc < AHS_IMMORTAL && --(*v.u.rc) == 0) ahs_free_obj(v);
}
AHS_INLINE void ahs_q_store(AV *slot, AV v) {
    AV old = *slot;
    *slot = ahs_q_retain(v);
    ahs_q_release(old);
}

/* Makes the address of a script-level variable known outside the program's own code, so the
   compiler reads the variable from memory after `setjmp` returns for a caught error. */
static void *volatile ahs_kept;
AHS_INLINE void ahs_q_keep(void *p) { ahs_kept = p; }

/* Int arithmetic: `ahs_arith` on two Ints. */
AHS_INLINE int64_t ahs_i_add(int64_t a, int64_t b) {
    int64_t r;
    if (AHS_RARE(__builtin_add_overflow(a, b, &r))) ahs_fail("Integer overflow");
    return r;
}
AHS_INLINE int64_t ahs_i_sub(int64_t a, int64_t b) {
    int64_t r;
    if (AHS_RARE(__builtin_sub_overflow(a, b, &r))) ahs_fail("Integer overflow");
    return r;
}
AHS_INLINE int64_t ahs_i_mul(int64_t a, int64_t b) {
    int64_t r;
    if (AHS_RARE(__builtin_mul_overflow(a, b, &r))) ahs_fail("Integer overflow");
    return r;
}
AHS_INLINE int64_t ahs_i_div(int64_t a, int64_t b) {
    if (AHS_RARE(b == 0)) ahs_fail("Division by zero");
    if (AHS_RARE(a == INT64_MIN && b == -1)) ahs_fail("Integer overflow");
    return a / b;
}
AHS_INLINE int64_t ahs_i_rem(int64_t a, int64_t b) {
    if (AHS_RARE(b == 0)) ahs_fail("Modulo by zero");
    if (AHS_RARE(a == INT64_MIN && b == -1)) ahs_fail("Integer overflow");
    return a % b;
}
/* `ahs_neg` and `ahs_f_abs` on an Int. */
AHS_INLINE int64_t ahs_i_neg(int64_t a) {
    if (AHS_RARE(a == INT64_MIN)) ahs_fail("Integer overflow on negation");
    return -a;
}
AHS_INLINE int64_t ahs_i_abs(int64_t a) {
    if (AHS_RARE(a == INT64_MIN)) ahs_fail("Integer overflow in `abs`");
    return a < 0 ? -a : a;
}

/* Float division and remainder: `ahs_arith` on two numbers that are not both Ints. */
AHS_INLINE double ahs_d_div(double a, double b) {
    if (AHS_RARE(b == 0.0)) ahs_fail("Division by zero");
    return a / b;
}
AHS_INLINE double ahs_d_rem(double a, double b) {
    if (AHS_RARE(b == 0.0)) ahs_fail("Modulo by zero");
    return fmod(a, b);
}

/* `ahs_arith` on two values of any kind: Int with Int and Float with Float here, the rest
   (and every error) in the runtime. */
AHS_INLINE AV ahs_q_add(AV a, AV b) {
    if (a.tag == AT_INT && b.tag == AT_INT) {
        int64_t r;
        if (!AHS_RARE(__builtin_add_overflow(a.u.i, b.u.i, &r))) return ahs_int(r);
    } else if (a.tag == AT_FLOAT && b.tag == AT_FLOAT) {
        return ahs_float(a.u.f + b.u.f);
    }
    return ahs_arith('+', a, b);
}
AHS_INLINE AV ahs_q_sub(AV a, AV b) {
    if (a.tag == AT_INT && b.tag == AT_INT) {
        int64_t r;
        if (!AHS_RARE(__builtin_sub_overflow(a.u.i, b.u.i, &r))) return ahs_int(r);
    } else if (a.tag == AT_FLOAT && b.tag == AT_FLOAT) {
        return ahs_float(a.u.f - b.u.f);
    }
    return ahs_arith('-', a, b);
}
AHS_INLINE AV ahs_q_mul(AV a, AV b) {
    if (a.tag == AT_INT && b.tag == AT_INT) {
        int64_t r;
        if (!AHS_RARE(__builtin_mul_overflow(a.u.i, b.u.i, &r))) return ahs_int(r);
    } else if (a.tag == AT_FLOAT && b.tag == AT_FLOAT) {
        return ahs_float(a.u.f * b.u.f);
    }
    return ahs_arith('*', a, b);
}
AHS_INLINE AV ahs_q_div(AV a, AV b) {
    if (a.tag == AT_INT && b.tag == AT_INT) {
        if (!AHS_RARE(b.u.i == 0 || (a.u.i == INT64_MIN && b.u.i == -1))) return ahs_int(a.u.i / b.u.i);
    } else if (a.tag == AT_FLOAT && b.tag == AT_FLOAT) {
        if (!AHS_RARE(b.u.f == 0.0)) return ahs_float(a.u.f / b.u.f);
    }
    return ahs_arith('/', a, b);
}
AHS_INLINE AV ahs_q_rem(AV a, AV b) {
    if (a.tag == AT_INT && b.tag == AT_INT) {
        if (!AHS_RARE(b.u.i == 0 || (a.u.i == INT64_MIN && b.u.i == -1))) return ahs_int(a.u.i % b.u.i);
    }
    return ahs_arith('%', a, b);
}

/* `ahs_cmp`, as a C truth value. */
AHS_INLINE bool ahs_q_cmp(int op, AV a, AV b) {
    if (a.tag == AT_INT && b.tag == AT_INT) {
        switch (op) {
        case AHS_EQ:
            return a.u.i == b.u.i;
        case AHS_NE:
            return a.u.i != b.u.i;
        case AHS_LT:
            return a.u.i < b.u.i;
        case AHS_LE:
            return a.u.i <= b.u.i;
        case AHS_GT:
            return a.u.i > b.u.i;
        default:
            return a.u.i >= b.u.i;
        }
    }
    if (a.tag == AT_FLOAT && b.tag == AT_FLOAT) return ahs_apply_f64(op, a.u.f, b.u.f);
    return ahs_cmp(op, a, b).u.b;
}

/* `ahs_truth`. */
AHS_INLINE bool ahs_q_truth(AV v) {
    if (v.tag == AT_BOOL) return v.u.b;
    return ahs_truth(v);
}

/* `ahs_index` with an Int index: an element of a list by its position from the front. */
AHS_INLINE AV ahs_q_index(AV t, int64_t i) {
    if (t.tag == AT_LIST && (uint64_t)i < (uint64_t)t.u.l->len) return ahs_q_retain(t.u.l->items[i]);
    return ahs_index(t, ahs_int(i));
}

/* `ahs_place_index` with an Int index: an element of a list nothing else holds. */
AHS_INLINE AV *ahs_q_place_index(AV *slot, int64_t i, bool insert) {
    if (slot->tag == AT_LIST && slot->u.l->rc == 1 && (uint64_t)i < (uint64_t)slot->u.l->len)
        return &slot->u.l->items[i];
    return ahs_place_index(slot, ahs_int(i), insert);
}

/* The number of values of the range `s..e`, after the checks a comprehension over the range
   makes: `ahs_range` (the list it would build) and then the loop limit. */
AHS_INLINE size_t ahs_q_range_len(int64_t s, int64_t e) {
    uint64_t n;
    if (e <= s) return 0;
    n = (uint64_t)e - (uint64_t)s;
    if (AHS_RARE(n > AHS_MAX_BUILT)) ahs_fail("Range size exceeds limit (%zu)", AHS_MAX_BUILT);
    if (AHS_RARE(n > AHS_MAX_LOOP_ITERATIONS)) ahs_loop_limit();
    return (size_t)n;
}

/* Room for `n` elements in a list just made by `ahs_list_new`. */
AHS_INLINE void ahs_q_list_reserve(AV list, size_t n) {
    AList *l = list.u.l;
    if (n > l->cap) {
        l->cap = n;
        l->items = (AV *)ahs_realloc(l->items, sizeof(AV) * n);
    }
}

/* `t[i]` tried without raising: 1 with the element in `*out` (a reference of its own); 2 when
   the element is missing in the way `ahs_index` reports as a missing key or an index out of
   bounds, both of which `a else b` recovers from; 0 for every other case (the caller then
   evaluates `t[i]` the ordinary way). */
AHS_INLINE int ahs_q_probe_index(AV t, AV i, AV *out) {
    size_t pos;
    if (t.tag == AT_MAP && i.tag == AT_STR) {
        if (!ahs_map_find(t.u.m, i.u.s, &pos)) return 2;
        *out = ahs_q_retain(t.u.m->vals[pos]);
        return 1;
    }
    if (t.tag == AT_LIST && i.tag == AT_INT) {
        int64_t len = (int64_t)t.u.l->len;
        int64_t real = i.u.i < 0 ? len + i.u.i : i.u.i;
        if (real < 0 || real >= len) return 2;
        *out = ahs_q_retain(t.u.l->items[real]);
        return 1;
    }
    return 0;
}

/* An element or a field read without a reference of its own. The answer is the collection's
   own value, good until the collection changes; the compiler uses these only in statements
   that change no variable before they have used it. Where the read is anything but the plain
   case, the runtime function runs and its result (which the caller releases) goes to `*own`. */
AHS_INLINE AV ahs_q_peek_index(AV t, int64_t i, AV *own) {
    if (t.tag == AT_LIST && (uint64_t)i < (uint64_t)t.u.l->len) return t.u.l->items[i];
    *own = ahs_index(t, ahs_int(i));
    return *own;
}
AHS_INLINE AV ahs_q_peek_at(AV t, AV i, AV *own) {
    if (i.tag == AT_INT) return ahs_q_peek_index(t, i.u.i, own);
    *own = ahs_index(t, i);
    return *own;
}

/* Where a field is in the records of one model: the model's table of names and the position.
   One of these stands at every place the program reads or writes a field by name. */
typedef struct {
    const char **names;
    size_t pos;
} AhsFieldCache;

AHS_INLINE size_t ahs_q_field_pos(AV m, const char *field, AhsFieldCache *c) {
    if (AHS_RARE(m.u.d->names != c->names)) {
        c->pos = ahs_field_pos(m, field);
        c->names = m.u.d->names;
    }
    return c->pos;
}
/* `ahs_field`. */
AHS_INLINE AV ahs_q_field(AV m, const char *field, AhsFieldCache *c) {
    if (m.tag == AT_MODEL) return ahs_q_retain(m.u.d->vals[ahs_q_field_pos(m, field, c)]);
    return ahs_field(m, field);
}
AHS_INLINE AV ahs_q_peek_field(AV m, const char *field, AhsFieldCache *c, AV *own) {
    if (m.tag == AT_MODEL) return m.u.d->vals[ahs_q_field_pos(m, field, c)];
    *own = ahs_field(m, field);
    return *own;
}
/* `ahs_place_field`. */
AHS_INLINE AV *ahs_q_place_field(AV *slot, const char *field, AhsFieldCache *c) {
    if (slot->tag == AT_MODEL) {
        size_t pos = ahs_q_field_pos(*slot, field, c);
        if (AHS_RARE(slot->u.d->rc != 1)) ahs_own(slot);
        return &slot->u.d->vals[pos];
    }
    return ahs_place_field(slot, field);
}

/* Text of an Int, as `sb_put_value` writes it; answers the length. */
AHS_INLINE size_t ahs_q_int_text(char out[24], int64_t v) {
    char tmp[24];
    size_t n = 0, k = 0;
    uint64_t u = v < 0 ? (uint64_t)0 - (uint64_t)v : (uint64_t)v;
    do {
        tmp[n++] = (char)('0' + u % 10);
        u /= 10;
    } while (u);
    if (v < 0) out[k++] = '-';
    while (n) out[k++] = tmp[--n];
    return k;
}

/* The builder of an interpolated string: short results never leave the stack buffer, so a
   string costs one allocation. It writes what `ahs_sb_lit` and `ahs_sb_value` write. */
typedef struct {
    char *p;
    size_t len, cap;
    char small[112];
} QB;
AHS_INLINE void ahs_qb_init(QB *b) {
    b->p = b->small;
    b->len = 0;
    b->cap = sizeof b->small;
}
AHS_FN void ahs_qb_grow(QB *b, size_t n) {
    size_t nc = b->cap * 2;
    while (nc < b->len + n) nc *= 2;
    if (b->p == b->small) {
        b->p = (char *)ahs_alloc(nc);
        memcpy(b->p, b->small, b->len);
    } else {
        b->p = (char *)ahs_realloc(b->p, nc);
    }
    b->cap = nc;
}
AHS_INLINE void ahs_qb_put(QB *b, const char *s, size_t n) {
    if (AHS_RARE(b->len + n > b->cap)) ahs_qb_grow(b, n);
    if (n) memcpy(b->p + b->len, s, n);
    b->len += n;
}
AHS_INLINE void ahs_qb_int(QB *b, int64_t v) {
    char text[24];
    size_t n = ahs_q_int_text(text, v);
    ahs_qb_put(b, text, n);
}
AHS_FN void ahs_qb_value(QB *b, AV v) {
    if (v.tag == AT_INT) {
        ahs_qb_int(b, v.u.i);
    } else if (v.tag == AT_STR) {
        ahs_qb_put(b, v.u.s->data, v.u.s->len);
    } else {
        SB s = {NULL, 0, 0};
        sb_put_value(&s, v, 0);
        ahs_qb_put(b, s.p ? s.p : "", s.len);
        free(s.p);
    }
}
AHS_FN AV ahs_qb_finish(QB *b) {
    AV v = ahs_str_new(b->p, b->len);
    if (b->p != b->small) free(b->p);
    return v;
}
