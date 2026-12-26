
/* ---------------------------------------------------------------- inline operations
 *
 * The compiler emits these where it knows how a value is held, or where the usual case of an
 * operation is short enough to stand in the generated code. Each one gives exactly what the
 * runtime function named beside it gives: a scalar form repeats that function's branch for
 * its kinds of operand, and an `ahs_q_` form tries the common kinds and hands every other
 * case, errors included, to the runtime function itself. */

#define AHS_INLINE static inline __attribute__((always_inline, unused))
#define AHS_RARE(x) __builtin_expect(!!(x), 0)
#define AHS_LIKELY(x) __builtin_expect(!!(x), 1)

/* `ahs_retain`, `ahs_release` and `ahs_store`: nothing to count for a number, a Bool or Unit. */
AHS_INLINE AV ahs_q_retain(AV v) {
    if (v.tag >= AT_STR && *v.u.rc < AHS_IMMORTAL) {
        if (AHS_RARE(ahs_par_on))
            ahs_retain_shared(v.u.rc);
        else
            (*v.u.rc)++;
    }
    return v;
}
AHS_INLINE void ahs_q_release(AV v) {
    if (v.tag >= AT_STR && *v.u.rc < AHS_IMMORTAL) {
        if (AHS_RARE(ahs_par_on))
            ahs_release_shared(v);
        else if (--(*v.u.rc) == 0)
            ahs_free_obj(v);
    }
}
AHS_INLINE void ahs_q_store(AV *slot, AV v) {
    AV old = *slot;
    *slot = ahs_q_retain(v);
    ahs_q_release(old);
}

/* Makes the address of a script-level variable known outside the program's own code, so the
   compiler reads the variable from memory after `setjmp` returns for a caught error. */
#if !defined(AHS_TLS_SLOW)
static AHS_TLS void *volatile ahs_kept;
#endif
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
/* `((a % b) + b) % b` (Python's `a % b`) with one division: `a % b` lies strictly between
   `-|b|` and `|b|`, so the last step only adds `b` back where the signs differ, and there
   the sum cannot overflow. Python's numbers have no top, so `INT64_MIN % -1` is 0. */
AHS_INLINE int64_t ahs_i_floormod(int64_t a, int64_t b) {
    if (AHS_RARE(b == -1)) return 0;
    int64_t r = ahs_i_rem(a, b);
    return r != 0 && (r ^ b) < 0 ? r + b : r;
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

/* The same three, and `-a` and `abs(a)`, in a Python program: past 64 bits the result is a
   Big (docs/DESIGN_V182.md). */
AHS_INLINE AV ahs_w_add(int64_t a, int64_t b) {
    int64_t r;
    if (!AHS_RARE(__builtin_add_overflow(a, b, &r))) return ahs_int(r);
    return ahs_big_arith('+', ahs_int(a), ahs_int(b));
}
AHS_INLINE AV ahs_w_sub(int64_t a, int64_t b) {
    int64_t r;
    if (!AHS_RARE(__builtin_sub_overflow(a, b, &r))) return ahs_int(r);
    return ahs_big_arith('-', ahs_int(a), ahs_int(b));
}
AHS_INLINE AV ahs_w_mul(int64_t a, int64_t b) {
    int64_t r;
    if (!AHS_RARE(__builtin_mul_overflow(a, b, &r))) return ahs_int(r);
    return ahs_big_arith('*', ahs_int(a), ahs_int(b));
}
AHS_INLINE AV ahs_w_neg(int64_t a) {
    if (!AHS_RARE(a == INT64_MIN)) return ahs_int(-a);
    return ahs_neg(ahs_int(a));
}
AHS_INLINE AV ahs_w_abs(int64_t a) {
    if (!AHS_RARE(a == INT64_MIN)) return ahs_int(a < 0 ? -a : a);
    return ahs_f_abs(ahs_int(a));
}

/* Float division and remainder: `ahs_arith` on two numbers that are not both Ints. */
AHS_INLINE double ahs_d_div(double a, double b) {
    if (AHS_RARE(b == 0.0))
        ahs_fail(ahs_py_order ? "ZeroDivisionError: float division by zero" : "Division by zero");
    return a / b;
}
/* The same with a whole number on the left: Python says `division by zero` of `1 / 0`, whose
   right side a `.py` program's `/` made a Float. */
AHS_INLINE double ahs_d_divi(double a, double b) {
    if (AHS_RARE(b == 0.0)) ahs_fail("Division by zero");
    return a / b;
}
AHS_INLINE double ahs_d_rem(double a, double b) {
    if (AHS_RARE(b == 0.0))
        ahs_fail(ahs_py_order ? "ZeroDivisionError: float modulo by zero" : "Modulo by zero");
    return fmod(a, b);
}
/* Python's `a // k` for a whole number and a literal `k` from 1 to 2^30. */
AHS_INLINE int64_t ahs_i_floordivk(int64_t a, int64_t k) {
    int64_t q = a / k;
    return a % k < 0 ? q - 1 : q;
}
/* Python's `a // b` of two Floats: CPython's float floor division (`pyrt::float_floor_div`),
   a whole number however far `a - a % b` is from one. */
AHS_INLINE double ahs_d_floordiv(double x, double y) {
    double m, div, fl;
    if (AHS_RARE(y == 0.0)) ahs_fail("ZeroDivisionError: float floor division by zero");
    m = fmod(x, y);
    div = (x - m) / y;
    if (m != 0.0 && ((y < 0.0) != (m < 0.0))) div -= 1.0;
    if (div == 0.0) return copysign(0.0, x / y);
    fl = floor(div);
    return div - fl > 0.5 ? fl + 1.0 : fl;
}
/* Python's `a % b` of two Floats: the remainder with the sign of `b`, `0.0` signed as `b`
   (`python_mod` in pyrt.rs), exact where `((a % b) + b) % b` loses the low digits. */
AHS_INLINE double ahs_d_floormod(double a, double b) {
    double r = ahs_d_rem(a, b);
    if (r != 0.0 && ((r < 0.0) != (b < 0.0))) return r + b;
    return r == 0.0 ? copysign(0.0, b) : r;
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
/* `x += v` (and `x = x + v`) on the slot of `x`. A text that only `x` owns has `v`'s text
   added in place, its room doubling as it grows, so a text built piece by piece costs time in
   step with its length. Every other case is `x + v`, stored. */
AHS_FN void ahs_append_place_any(AV *slot, AV v) {
    if (slot->tag == AT_STR && v.tag == AT_STR && slot->u.s->rc == 1 && v.u.s != slot->u.s) {
        AStr *s = slot->u.s;
        size_t add = v.u.s->len, need = s->len + add;
        if (need > (size_t)AHS_MAX_BUILT * 4) ahs_fail_built_limit("String too long (%zu bytes)", need);
        if (need > s->cap) {
            size_t cap = s->cap * 2;
            if (cap < need) cap = need;
            if (cap < 32) cap = 32;
            if (cap > (size_t)AHS_MAX_BUILT * 4) cap = need;
            s = (AStr *)ahs_realloc(s, sizeof(AStr) + cap + 1);
            s->cap = cap;
            slot->u.s = s;
        }
        memcpy(s->data + s->len, v.u.s->data, add);
        s->len = need;
        s->data[need] = '\0';
        if (s->chars) s->chars += utf8_count(v.u.s->data, add);
        free(s->marks);
        s->marks = NULL;
        return;
    }
    if (ahs_py_order && slot->tag == AT_LIST && v.tag == AT_LIST && !slot->u.l->tuple && !v.u.l->tuple) {
        /* The list itself grows, under every name it has. `v` may be the same list. */
        AV into = ahs_retain(*slot);
        size_t k, n = v.u.l->len;
        if (into.u.l->len + n > AHS_MAX_BUILT)
            ahs_release(ahs_q_add(*slot, v)); /* stops with the limit's message */
        for (k = 0; k < n; k++) ahs_list_push_move(into, ahs_retain(v.u.l->items[k]));
        ahs_release(into);
        return;
    }
    {
        AV r = ahs_q_add(*slot, v);
        ahs_q_store(slot, r);
        ahs_q_release(r);
    }
}
/* `i += 1` on a whole number stays here, without a call. */
AHS_INLINE void ahs_append_place(AV *slot, AV v) {
    if (slot->tag == AT_INT && v.tag == AT_INT) {
        int64_t r;
        if (!AHS_RARE(__builtin_add_overflow(slot->u.i, v.u.i, &r))) {
            slot->u.i = r;
            return;
        }
    }
    ahs_append_place_any(slot, v);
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

/* Python's `a % b` and `a // k` of values held as `AV`: two Ints here, the rest in the
   runtime. */
AHS_FN AV ahs_f___py_mod(AV a, AV b);
AHS_FN AV ahs_py_floordivk(AV a, int64_t k);
AHS_INLINE AV ahs_q_floormod(AV a, AV b) {
    if (a.tag == AT_INT && b.tag == AT_INT && !AHS_RARE(b.u.i == 0 || b.u.i == -1)) {
        int64_t r = a.u.i % b.u.i;
        return ahs_int(r != 0 && (r ^ b.u.i) < 0 ? r + b.u.i : r);
    }
    return ahs_f___py_mod(a, b);
}
AHS_INLINE AV ahs_q_floordivk(AV a, int64_t k) {
    if (a.tag == AT_INT) return ahs_int(ahs_i_floordivk(a.u.i, k));
    return ahs_py_floordivk(a, k);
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

/* `ahs_list_push_move` with room already there done in place: a comprehension's push
   (docs/DESIGN_V199.md). */
AHS_INLINE void ahs_q_push_move(AV list, AV x) {
    AList *l = list.u.l;
    if (AHS_LIKELY(l->len < l->cap && l->len < AHS_MAX_BUILT)) {
        l->items[l->len++] = x;
        return;
    }
    ahs_list_push_move(list, x);
}

/* Script lists that only ever hold True and False, held as bytes (docs/DESIGN_V199.md):
   the position `i` names, checked as a list's index is. */
AHS_INLINE size_t ahs_pk_at(int64_t i, size_t n, int write) {
    if (AHS_LIKELY((uint64_t)i < (uint64_t)n)) return (size_t)i;
    return ahs_resolve_index(ahs_int(i), n, write && ahs_py_order ? "List assignment" : "List");
}
AHS_FN size_t ahs_pk_at_v(AV i, size_t n, int write) {
    if (i.tag == AT_INT) return ahs_pk_at(i.u.i, n, write);
    return ahs_resolve_index(i, n, write && ahs_py_order ? "List assignment" : "List");
}
AHS_FN void ahs_pk_fill(uint8_t **p, size_t *len, size_t n, int v) {
    uint8_t *q = (uint8_t *)ahs_alloc(n ? n : 1);
    memset(q, v, n);
    free(*p);
    *p = q;
    *len = n;
}
/* `[b] * n` with a whole-number count, as `ahs_repeat_list` counts. */
AHS_FN size_t ahs_pk_count(int64_t n) {
    size_t count = n < 0 ? 0 : (size_t)n;
    ahs_check_product(1, count, "*");
    return count;
}
/* The list the program would have made, as bytes. */
AHS_FN void ahs_pk_from(uint8_t **p, size_t *len, AV list) {
    size_t k, n = list.u.l->len;
    uint8_t *q = (uint8_t *)ahs_alloc(n ? n : 1);
    for (k = 0; k < n; k++) q[k] = (uint8_t)ahs_truth(list.u.l->items[k]);
    free(*p);
    *p = q;
    *len = n;
}

/* Room for `n` elements in a list just made by `ahs_list_new`. */
AHS_INLINE void ahs_q_list_reserve(AV list, size_t n) {
    AList *l = list.u.l;
    if (n > l->cap) ahs_list_compact(l);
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
    if (t.tag == AT_MAP && i.tag == AT_STR && ahs_key_plain(i.u.s)) {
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
#if defined(AHS_TLS_SLOW)
    if (AHS_RARE(ahs_par_on)) return ahs_field_pos(m, field);
#endif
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
    AV v;
    if (b->len > (size_t)AHS_MAX_BUILT * 4) {
        size_t n = b->len;
        if (b->p != b->small) free(b->p);
        ahs_fail_built_limit("String too long (%zu bytes)", n);
    }
    v = ahs_str_new(b->p, b->len);
    if (b->p != b->small) free(b->p);
    return v;
}

/* `x = "{x}..."`: the text of `rest` (the parts after `{x}`) added to `x`, in place when `x`
   is a text only it owns; else `x` written as text, then `rest`, as the interpolation
   writes it. */
AHS_FN void ahs_text_append_place(AV *slot, AV rest) {
    if (slot->tag == AT_STR && slot->u.s->rc == 1) {
        ahs_append_place(slot, rest);
        return;
    }
    {
        QB b;
        AV r;
        ahs_qb_init(&b);
        ahs_qb_value(&b, *slot);
        ahs_qb_put(&b, rest.u.s->data, rest.u.s->len);
        r = ahs_qb_finish(&b);
        ahs_q_store(slot, r);
        ahs_q_release(r);
    }
}

/* ------------------------------------------------------------------ files */

/* `file_read(path)` and `file_write(path, text)`. The words of a failure are the
   interpreter's: "<name> failed for `<path>`: <what the system says> (os error <n>)". */
#ifdef _WIN32
#include <wchar.h>
__declspec(dllimport) unsigned long __stdcall GetLastError(void);
__declspec(dllimport) unsigned long __stdcall FormatMessageA(unsigned long, const void *,
                                                             unsigned long, unsigned long, char *,
                                                             unsigned long, va_list *);
__declspec(dllimport) int __stdcall MultiByteToWideChar(unsigned int, unsigned long, const char *,
                                                        int, wchar_t *, int);
#endif

/* The system's own number for the failure that just happened. */
static long ahs_file_errno(void) {
#ifdef _WIN32
    unsigned long code = GetLastError();
    if (code) return (long)code;
#endif
    return (long)errno;
}

/* Fails with `<name> failed for `<path>`: <why>`; `why` NULL takes the system's words for
   `code`. */
static AHS_NORETURN void ahs_file_fail(const char *name, const AStr *path, const char *why,
                                       long code) {
    char sys[600];
    char tail[40];
    size_t name_len = strlen(name), why_len, tail_len = 0, n;
    char *msg;
    if (!why) {
#ifdef _WIN32
        /* 0x1000: from the system's table; 0x200: no inserts. */
        unsigned long got =
            FormatMessageA(0x1000UL | 0x200UL, NULL, (unsigned long)code, 0, sys, sizeof sys, NULL);
        while (got && (sys[got - 1] == '\r' || sys[got - 1] == '\n' || sys[got - 1] == ' ' ||
                       sys[got - 1] == '\t'))
            got--;
        sys[got] = '\0';
        if (!got) snprintf(sys, sizeof sys, "OS Error %ld (FormatMessageW() returned error)", code);
#else
        snprintf(sys, sizeof sys, "%s", strerror((int)code));
#endif
        why = sys;
        tail_len = (size_t)snprintf(tail, sizeof tail, " (os error %ld)", code);
    }
    why_len = strlen(why);
    n = name_len + 13 + path->len + 3 + why_len + tail_len;
    msg = (char *)malloc(n + 1);
    if (!msg) ahs_fatal("out of memory");
    n = 0;
    memcpy(msg + n, name, name_len);
    n += name_len;
    memcpy(msg + n, " failed for `", 13);
    n += 13;
    memcpy(msg + n, path->data, path->len);
    n += path->len;
    memcpy(msg + n, "`: ", 3);
    n += 3;
    memcpy(msg + n, why, why_len);
    n += why_len;
    memcpy(msg + n, tail, tail_len);
    n += tail_len;
    msg[n] = '\0';
    ahs_fail_msg(msg, n);
}

static const AStr *ahs_file_text_arg(AV v, const char *name) {
    if (v.tag != AT_STR) ahs_fail("Expected string argument in `%s`, found %s", name, ahs_type_name(v));
    return v.u.s;
}

static FILE *ahs_file_open(const char *name, const AStr *path, int writing) {
    FILE *f;
    if (memchr(path->data, '\0', path->len)) {
#ifdef _WIN32
        ahs_file_fail(name, path, "strings passed to WinAPI cannot contain NULs", 0);
#else
        ahs_file_fail(name, path, "file name contained an unexpected NUL byte", 0);
#endif
    }
    errno = 0;
#ifdef _WIN32
    {
        int wide = MultiByteToWideChar(65001U, 0, path->data, (int)path->len, NULL, 0);
        wchar_t *w = (wchar_t *)malloc(((size_t)wide + 1) * sizeof(wchar_t));
        if (!w) ahs_fatal("out of memory");
        if (wide) MultiByteToWideChar(65001U, 0, path->data, (int)path->len, w, wide);
        w[wide] = L'\0';
        f = _wfopen(w, writing == 2 ? L"ab" : writing ? L"wb" : L"rb");
        if (!f) {
            long code = ahs_file_errno();
            free(w);
            ahs_file_fail(name, path, NULL, code);
        }
        free(w);
    }
#else
    f = fopen(path->data, writing == 2 ? "ab" : writing ? "wb" : "rb");
    if (!f) ahs_file_fail(name, path, NULL, ahs_file_errno());
#endif
    return f;
}

/* Whether `p[0..n]` is well-formed UTF-8, by the rules Rust's text type keeps. */
static int ahs_utf8_valid(const unsigned char *p, size_t n) {
    size_t i = 0;
    while (i < n) {
        unsigned char c = p[i], lo = 0x80, hi = 0xBF;
        size_t more;
        if (c < 0x80) {
            i++;
            continue;
        }
        if (c >= 0xC2 && c <= 0xDF) {
            more = 1;
        } else if (c >= 0xE0 && c <= 0xEF) {
            more = 2;
            if (c == 0xE0) lo = 0xA0;
            if (c == 0xED) hi = 0x9F;
        } else if (c >= 0xF0 && c <= 0xF4) {
            more = 3;
            if (c == 0xF0) lo = 0x90;
            if (c == 0xF4) hi = 0x8F;
        } else {
            return 0;
        }
        if (n - i <= more || p[i + 1] < lo || p[i + 1] > hi) return 0;
        if (more >= 2 && (p[i + 2] & 0xC0) != 0x80) return 0;
        if (more == 3 && (p[i + 3] & 0xC0) != 0x80) return 0;
        i += more + 1;
    }
    return 1;
}

AHS_FN AV ahs_f_file_read(AV path_v) {
    const AStr *path = ahs_file_text_arg(path_v, "file_read");
    FILE *f = ahs_file_open("file_read", path, 0);
    char *buf = NULL;
    size_t len = 0, cap = 0;
    AV text;
    for (;;) {
        size_t got;
        if (len == cap) {
            size_t want = cap ? cap * 2 : 8192;
            char *grown = (char *)realloc(buf, want);
            if (!grown) {
                free(buf);
                fclose(f);
                ahs_fatal("out of memory");
            }
            buf = grown;
            cap = want;
        }
        errno = 0;
        got = fread(buf + len, 1, cap - len, f);
        len += got;
        if (got == 0) {
            if (ferror(f)) {
                long code = ahs_file_errno();
                free(buf);
                fclose(f);
                ahs_file_fail("file_read", path, NULL, code);
            }
            break;
        }
        if (len > (size_t)AHS_MAX_BUILT * 4) {
            free(buf);
            fclose(f);
            ahs_fail_built_limit("String too long (more than %zu bytes)", (size_t)AHS_MAX_BUILT * 4);
        }
    }
    fclose(f);
    if (!ahs_utf8_valid((const unsigned char *)buf, len)) {
        free(buf);
        ahs_file_fail("file_read", path, "stream did not contain valid UTF-8", 0);
    }
    text = ahs_str_new(buf ? buf : "", len);
    free(buf);
    return text;
}

AHS_FN AV ahs_f_file_write(AV path_v, AV text_v) {
    const AStr *path = ahs_file_text_arg(path_v, "file_write");
    const AStr *text = ahs_file_text_arg(text_v, "file_write");
    FILE *f = ahs_file_open("file_write", path, 1);
    errno = 0;
    if ((text->len && fwrite(text->data, 1, text->len, f) != text->len) || fflush(f) != 0) {
        long code = ahs_file_errno();
        fclose(f);
        ahs_file_fail("file_write", path, NULL, code);
    }
    fclose(f);
    return ahs_bool(true);
}

/* Python's rules (pyrt.rs) that need the runtime above. */

/* `open(path, "a").write(text)`: `text` added at the end of the file, made if needed. */
AHS_FN AV ahs_f___py_append(AV path_v, AV text_v) {
    FILE *f;
    if (path_v.tag != AT_STR) ahs_fail("`write` needs a text, found %s", ahs_type_name(path_v));
    if (text_v.tag != AT_STR) ahs_fail("`write` needs a text, found %s", ahs_type_name(text_v));
    f = ahs_file_open("write", path_v.u.s, 2);
    errno = 0;
    if ((text_v.u.s->len && fwrite(text_v.u.s->data, 1, text_v.u.s->len, f) != text_v.u.s->len) ||
        fflush(f) != 0) {
        long code = ahs_file_errno();
        fclose(f);
        ahs_file_fail("write", path_v.u.s, NULL, code);
    }
    fclose(f);
    return ahs_unit();
}

/* `sys.exit(status)`: the run ends with that status; a text goes to the error stream and
   the status is 1. No `try` takes it. */
AHS_FN AV ahs_f___py_exit(AV v) {
    int status;
    if (v.tag == AT_UNIT)
        status = 0;
    else if (v.tag == AT_INT)
        status = (int)(v.u.i & 0xff);
    else if (v.tag == AT_BOOL)
        status = v.u.b ? 1 : 0;
    else {
        AV text = ahs_to_str(v);
        fflush(stdout);
        fwrite(text.u.s->data, 1, text.u.s->len, stderr);
        fputc('\n', stderr);
        ahs_release(text);
        status = 1;
    }
    fflush(stdout);
    fflush(stderr);
    exit(status);
}

/* `time.time()`, to the second (C99 has no finer clock on every system). */
AHS_FN AV ahs_f___py_now(void) { return ahs_float((double)time(NULL)); }

/* `a | b`, `a & b`, `a ^ b` (`bits` in pyrt.rs): whole numbers and Bools by their bits,
   sets (lists of distinct values) by their members, maps merged by `|`. */
static AV ahs_py_bits(char sign, AV a, AV b) {
    if (a.tag == AT_INT && b.tag == AT_INT)
        return ahs_int(sign == '|' ? (a.u.i | b.u.i) : sign == '&' ? (a.u.i & b.u.i) : (a.u.i ^ b.u.i));
    if (AHS_RARE((a.tag == AT_BIG || b.tag == AT_BIG) &&
                 (a.tag == AT_INT || a.tag == AT_BIG || a.tag == AT_BOOL) &&
                 (b.tag == AT_INT || b.tag == AT_BIG || b.tag == AT_BOOL)))
        return big_bitop(sign, a, b);
    if (a.tag == AT_BOOL && b.tag == AT_BOOL)
        return ahs_bool(sign == '|' ? (a.u.b | b.u.b) : sign == '&' ? (a.u.b & b.u.b) : (a.u.b ^ b.u.b));
    if (a.tag == AT_LIST && b.tag == AT_LIST) {
        AV in_a = ahs_map_new(), in_b = ahs_map_new(), out = ahs_list_new(0);
        size_t k, pos;
        for (k = 0; k < a.u.l->len; k++) {
            AV key = ahs_key_owned(a.u.l->items[k]);
            ahs_map_set(in_a, key, ahs_unit());
            ahs_release(key);
        }
        for (k = 0; k < b.u.l->len; k++) {
            AV key = ahs_key_owned(b.u.l->items[k]);
            ahs_map_set(in_b, key, ahs_unit());
            ahs_release(key);
        }
#define AHS_MEMBER(set, v)                                                                     \
    ({                                                                                         \
        AV key_ = ahs_key_owned(v);                                                            \
        int found_ = ahs_map_find((set).u.m, key_.u.s, &pos);                                  \
        ahs_release(key_);                                                                     \
        found_;                                                                                \
    })
        if (sign == '|') {
            for (k = 0; k < a.u.l->len; k++) ahs_list_push_move(out, ahs_retain(a.u.l->items[k]));
            for (k = 0; k < b.u.l->len; k++)
                if (!AHS_MEMBER(in_a, b.u.l->items[k]))
                    ahs_list_push_move(out, ahs_retain(b.u.l->items[k]));
        } else if (sign == '&') {
            for (k = 0; k < a.u.l->len; k++)
                if (AHS_MEMBER(in_b, a.u.l->items[k]))
                    ahs_list_push_move(out, ahs_retain(a.u.l->items[k]));
        } else {
            for (k = 0; k < a.u.l->len; k++)
                if (!AHS_MEMBER(in_b, a.u.l->items[k]))
                    ahs_list_push_move(out, ahs_retain(a.u.l->items[k]));
            for (k = 0; k < b.u.l->len; k++)
                if (!AHS_MEMBER(in_a, b.u.l->items[k]))
                    ahs_list_push_move(out, ahs_retain(b.u.l->items[k]));
        }
#undef AHS_MEMBER
        ahs_release(in_a);
        ahs_release(in_b);
        return out;
    }
    if (AHS_IS_SET(a) && AHS_IS_SET(b)) {
        AV out = ahs_map_new();
        size_t k, pos;
        out.u.m->kind = a.u.m->kind;
        ahs_map_sort(a.u.m);
        ahs_map_sort(b.u.m);
        if (a.u.m == b.u.m && sign != '^') { /* a copy */
            ahs_set_room_for(out.u.m, a.u.m);
            for (k = 0; k < a.u.m->len; k++) ahs_map_set(out, a.u.m->keys[k], ahs_bool(true));
            return out;
        }
        if (sign == '&') {
            /* The smaller one is walked, and asked of the other. */
            AMap *few = a.u.m->len < b.u.m->len ? a.u.m : b.u.m;
            AMap *many = few == a.u.m ? b.u.m : a.u.m;
            for (k = 0; k < few->len; k++)
                if (ahs_map_find(many, few->keys[k].u.s, &pos))
                    ahs_map_set(out, few->keys[k], ahs_bool(true));
            return out;
        }
        if (sign == '^') {
            /* A copy of `b`, from which each member of `a` is taken, or to which it is added. */
            ahs_set_room_for(out.u.m, b.u.m);
            for (k = 0; k < b.u.m->len; k++) ahs_map_set(out, b.u.m->keys[k], ahs_bool(true));
            for (k = 0; k < a.u.m->len; k++) {
                AV key = a.u.m->keys[k];
                if (ahs_map_find(b.u.m, key.u.s, &pos)) {
                    AV member = ahs_key_value(key);
                    ahs_mm_remove(&out, member);
                    ahs_release(member);
                } else {
                    ahs_map_set(out, key, ahs_bool(true));
                }
            }
            return out;
        }
        ahs_set_room_for(out.u.m, a.u.m);
        for (k = 0; k < a.u.m->len; k++) ahs_map_set(out, a.u.m->keys[k], ahs_bool(true));
        ahs_set_room_for(out.u.m, b.u.m);
        for (k = 0; k < b.u.m->len; k++)
            if (!ahs_map_find(a.u.m, b.u.m->keys[k].u.s, &pos))
                ahs_map_set(out, b.u.m->keys[k], ahs_bool(true));
        return out;
    }
    if (a.tag == AT_MAP && b.tag == AT_MAP && !AHS_IS_SET(a) && !AHS_IS_SET(b) && sign == '|') {
        AV out = ahs_retain(a);
        size_t k;
        ahs_own_copy(&out);
        for (k = 0; k < b.u.m->len; k++) ahs_map_set(out, b.u.m->keys[k], b.u.m->vals[k]);
        return out;
    }
    ahs_fail("`%c` takes two sets, two whole numbers or two Bools%s, found %s and %s", sign,
             sign == '|' ? ", or two maps" : "", ahs_type_name(a), ahs_type_name(b));
}

AHS_FN AV ahs_f___py_bor(AV a, AV b) { return ahs_py_bits('|', a, b); }
/* `a is b`: one object, or one value where values have no identity to speak of. */
AHS_FN AV ahs_f___py_is(AV a, AV b) {
    if (a.tag != b.tag) return ahs_bool(false);
    if (a.tag == AT_LIST || a.tag == AT_MAP) return ahs_bool(a.u.rc == b.u.rc);
    if (a.tag == AT_MODEL)
        return ahs_bool(a.u.rc == b.u.rc ||
                        (!strcmp(a.u.d->name, "__pl_enum_Member") && ahs_struct_eq(a, b)));
    return ahs_bool(ahs_struct_eq(a, b));
}
/* `__py_fill(xs, ys)`: the list itself, under all its names, holds what `ys` holds. */
AHS_FN AV ahs_f___py_fill(AV xs, AV ys) {
    AList *l, *n;
    size_t k;
    AV was;
    if (xs.tag != AT_LIST || ys.tag != AT_LIST)
        ahs_fail("Only a list can be sorted or changed in part, found %s", ahs_type_name(xs));
    if (xs.u.l == ys.u.l) return ahs_unit();
    l = xs.u.l;
    n = ys.u.l;
    /* The old items go after the new ones are in: they may hold the last name of either. */
    was = ahs_list_new(l->len);
    for (k = 0; k < l->len; k++) ahs_list_push_move(was, l->items[k]);
    l->len = 0;
    for (k = 0; k < n->len; k++) ahs_list_push_move(xs, ahs_retain(n->items[k]));
    ahs_release(was);
    return ahs_unit();
}
AHS_FN AV ahs_f___py_band(AV a, AV b) { return ahs_py_bits('&', a, b); }
/* A bound of `xs[a:b] = ys`, clamped to the list as Python clamps it. */
static int64_t ahs_set_bound(AV v, int64_t open, int64_t len) {
    if (v.tag == AT_UNIT) return open;
    if (v.tag != AT_INT) ahs_fail("A slice bound must be an Int, found %s", ahs_type_name(v));
    if (v.u.i < 0) return v.u.i + len < 0 ? 0 : v.u.i + len;
    return v.u.i < len ? v.u.i : len;
}
/* `xs[a:b] = ys`: the list with that part replaced (`set_slice` in pyrt.rs). */
AHS_FN AV ahs_f___py_setslice(AV xs, AV a, AV b, AV ys) {
    int64_t len, s, e, k;
    AV news, out;
    if (xs.tag != AT_LIST) ahs_fail("Only a list takes `xs[a:b] = ..`, found %s", ahs_type_name(xs));
    len = (int64_t)xs.u.l->len;
    s = ahs_set_bound(a, 0, len);
    e = ahs_set_bound(b, len, len);
    if (e < s) e = s;
    news = ahs_iter(ys);
    out = ahs_list_new((size_t)(len - (e - s)) + news.u.l->len);
    for (k = 0; k < s; k++) ahs_list_push_move(out, ahs_retain(xs.u.l->items[k]));
    for (k = 0; k < (int64_t)news.u.l->len; k++) ahs_list_push_move(out, ahs_retain(news.u.l->items[k]));
    for (k = e; k < len; k++) ahs_list_push_move(out, ahs_retain(xs.u.l->items[k]));
    ahs_release(news);
    return out;
}
/* `xs[a:b:step] = ys`: the places Python's slice takes, each given the next element. */
AHS_FN AV ahs_f___py_setstep(AV xs, AV a, AV b, AV step, AV ys) {
    int64_t st, len, s, e, i, n = 0, k;
    AV news, out;
    if (step.tag == AT_UNIT) st = 1;
    else if (step.tag != AT_INT) ahs_fail("A slice step must be an Int, found %s", ahs_type_name(step));
    else st = step.u.i;
    if (st == 0) ahs_fail("A slice step cannot be 0");
    if (st == 1) return ahs_f___py_setslice(xs, a, b, ys);
    if (xs.tag != AT_LIST) ahs_fail("Only a list takes `xs[a:b:step] = ..`, found %s", ahs_type_name(xs));
    len = (int64_t)xs.u.l->len;
    if (st > 0) {
        s = a.tag == AT_UNIT ? 0 : ahs_set_bound(a, 0, len);
        e = b.tag == AT_UNIT ? len : ahs_set_bound(b, len, len);
    } else {
        int64_t v;
        if (a.tag == AT_UNIT) s = len - 1;
        else {
            if (a.tag != AT_INT) ahs_fail("A slice bound must be an Int, found %s", ahs_type_name(a));
            v = a.u.i < 0 ? a.u.i + len : a.u.i;
            s = v < -1 ? -1 : (v > len - 1 ? len - 1 : v);
        }
        if (b.tag == AT_UNIT) e = -1;
        else {
            if (b.tag != AT_INT) ahs_fail("A slice bound must be an Int, found %s", ahs_type_name(b));
            v = b.u.i < 0 ? b.u.i + len : b.u.i;
            e = v < -1 ? -1 : (v > len - 1 ? len - 1 : v);
        }
    }
    for (i = s; (st > 0 && i < e) || (st < 0 && i > e); i += st) n++;
    news = ahs_iter(ys);
    if ((int64_t)news.u.l->len != n) {
        size_t got = news.u.l->len;
        ahs_release(news);
        ahs_fail("attempt to assign sequence of size %zu to extended slice of size %lld", got,
                 (long long)n);
    }
    out = ahs_list_new((size_t)len);
    for (k = 0; k < len; k++) ahs_list_push_move(out, ahs_retain(xs.u.l->items[k]));
    for (i = s, k = 0; k < n; i += st, k++) {
        ahs_release(out.u.l->items[i]);
        out.u.l->items[i] = ahs_retain(news.u.l->items[k]);
    }
    ahs_release(news);
    return out;
}
/* What a generator that never ends was asked for (`GENB_FN` in pyrt.rs): taken once. */
static int64_t ahs_gen_budget = 0;
AHS_FN AV ahs_f___py_genb(void) {
    int64_t n = ahs_gen_budget;
    ahs_gen_budget = 0;
    if (n == 0)
        ahs_fail("This generator never ends, and this use of it would take all its values: walk it "
                 "with `for` and `break`, or take a part with `islice(g(), n)` or `next(g())`");
    return ahs_int(n);
}
AHS_FN AV ahs_f___py_setgenb(AV n) {
    if (n.tag == AT_INT) ahs_gen_budget = n.u.i > 1 ? n.u.i : 1;
    return ahs_unit();
}
/* `a % b` with the sign of `b` (`python_mod` in pyrt.rs): for a divisor that cannot be read
   twice. */
AHS_FN AV ahs_f___py_shl(AV a, AV n) { return ahs_whole_shift(a, n, 1); }
AHS_FN AV ahs_f___py_shr(AV a, AV n) { return ahs_whole_shift(a, n, 0); }
AHS_FN AV ahs_f___py_mod(AV a, AV b) {
    AV r;
#define AHS_NUMT(v) ((v).tag == AT_INT || (v).tag == AT_BIG || (v).tag == AT_FLOAT || (v).tag == AT_BOOL)
#define AHS_PLAINT(v) (AHS_NUMT(v) || (v).tag == AT_LIST || (v).tag == AT_MAP || (v).tag == AT_UNIT)
    /* Two values Python cannot take a remainder of: its words (`python_mod` in pyrt.rs). A
       text on the left is a format, which `ahs_arith` reads. */
    if (ahs_py_order && a.tag != AT_STR && AHS_PLAINT(a) && (AHS_PLAINT(b) || b.tag == AT_STR) &&
        !(AHS_NUMT(a) && AHS_NUMT(b)))
        ahs_fail("TypeError: unsupported operand type(s) for %%: '%s' and '%s'", ahs_kind_name(a),
                 ahs_kind_name(b));
#undef AHS_NUMT
#undef AHS_PLAINT
    r = ahs_arith('%', a, b);
    if (AHS_RARE(r.tag == AT_BIG || b.tag == AT_BIG) && (r.tag == AT_INT || r.tag == AT_BIG) &&
        (b.tag == AT_INT || b.tag == AT_BIG)) {
        if (ahs_whole_sign(r) != 0 && ahs_whole_sign(r) != ahs_whole_sign(b)) {
            AV t = ahs_arith('+', r, b);
            ahs_release(r);
            return t;
        }
        return r;
    }
    if (r.tag == AT_INT && b.tag == AT_INT) {
        if (r.u.i != 0 && ((r.u.i < 0) != (b.u.i < 0))) r.u.i += b.u.i;
    } else if (r.tag == AT_FLOAT && (b.tag == AT_FLOAT || b.tag == AT_INT)) {
        double y = b.tag == AT_FLOAT ? b.u.f : (double)b.u.i;
        if (r.u.f != 0.0 && ((r.u.f < 0.0) != (y < 0.0))) r.u.f += y;
        else if (r.u.f == 0.0) r.u.f = copysign(0.0, y);
    }
    return r;
}
/* `a // b` with a Float on a side (`python_fdiv` in pyrt.rs): CPython's float floor
   division, a whole number however far `a - a % b` is from one. */
AHS_FN AV ahs_f___py_fdiv(AV a, AV b) {
    double x, y;
    if (AHS_RARE((a.tag == AT_BIG && b.tag == AT_FLOAT) || (a.tag == AT_FLOAT && b.tag == AT_BIG))) {
        x = a.tag == AT_FLOAT ? a.u.f : big_to_double(a.u.g);
        y = b.tag == AT_FLOAT ? b.u.f : big_to_double(b.u.g);
        return ahs_float(ahs_d_floordiv(x, y));
    }
    if ((a.tag != AT_FLOAT && a.tag != AT_INT) || (b.tag != AT_FLOAT && b.tag != AT_INT) ||
        (a.tag == AT_INT && b.tag == AT_INT))
        return ahs_arith('/', a, b);
    x = a.tag == AT_FLOAT ? a.u.f : (double)a.u.i;
    y = b.tag == AT_FLOAT ? b.u.f : (double)b.u.i;
    return ahs_float(ahs_d_floordiv(x, y));
}
/* Python's `a // b` of a divisor held in a name (`python_floordiv` in pyrt.rs). */
AHS_FN AV ahs_f___py_floordiv(AV a, AV b) {
    int na, nb, fl, zero;
    AV m, d, q, a0 = a, b0 = b;
    if (ahs_py_order) {
        if (a.tag == AT_BOOL) a = ahs_int(a.u.b ? 1 : 0);
        if (b.tag == AT_BOOL) b = ahs_int(b.u.b ? 1 : 0);
    }
    if (a.tag == AT_INT && b.tag == AT_INT) {
        if (b.u.i == 0)
            ahs_fail(ahs_py_order ? "ZeroDivisionError: integer division or modulo by zero"
                                  : "Division by zero");
        if (!(a.u.i == INT64_MIN && b.u.i == -1)) {
            int64_t qi = a.u.i / b.u.i, r = a.u.i % b.u.i;
            return ahs_int(r != 0 && ((r < 0) != (b.u.i < 0)) ? qi - 1 : qi);
        }
    }
    na = a.tag == AT_INT || a.tag == AT_FLOAT || a.tag == AT_BIG;
    nb = b.tag == AT_INT || b.tag == AT_FLOAT || b.tag == AT_BIG;
    if (na && nb) {
        fl = a.tag == AT_FLOAT || b.tag == AT_FLOAT;
        zero = (b.tag == AT_INT && b.u.i == 0) || (b.tag == AT_FLOAT && b.u.f == 0.0);
        if (zero)
            ahs_fail(!ahs_py_order ? "Division by zero"
                     : fl          ? "ZeroDivisionError: float floor division by zero"
                                   : "ZeroDivisionError: integer division or modulo by zero");
        if (fl) return ahs_f___py_fdiv(a, b);
        m = ahs_f___py_mod(a, b);
        d = ahs_arith('-', a, m);
        ahs_release(m);
        q = ahs_arith('/', d, b);
        ahs_release(d);
        return q;
    }
    if (ahs_py_order &&
        (a.tag == AT_UNIT || a.tag == AT_STR || a.tag == AT_LIST || a.tag == AT_MAP || na) &&
        (b.tag == AT_UNIT || b.tag == AT_STR || b.tag == AT_LIST || b.tag == AT_MAP || nb))
        ahs_fail("TypeError: unsupported operand type(s) for //: '%s' and '%s'", ahs_kind_name(a0),
                 ahs_kind_name(b0));
    /* Anything else divides as the program's `/` does, rounded down. */
    q = ahs_arith('/', a, b);
    if (q.tag == AT_FLOAT) {
        ahs_release(q);
        return ahs_f___py_fdiv(a, b);
    }
    m = ahs_arith('%', a, b);
    if (ahs_truth(ahs_cmp(AHS_NE, m, ahs_int(0))) &&
        ahs_truth(ahs_cmp(AHS_LT, a, ahs_int(0))) != ahs_truth(ahs_cmp(AHS_LT, b, ahs_int(0)))) {
        AV one = ahs_arith('-', q, ahs_int(1));
        ahs_release(q);
        q = one;
    }
    ahs_release(m);
    return q;
}
/* The key `@cache` keeps a result under (`cache_key` in pyrt.rs): one number for small whole
   numbers, the list of the arguments otherwise. */
static AV ahs_cache_key(const AV *args, int n, int bits) {
    int64_t packed = 0;
    int i;
    for (i = 0; i < n; i++) {
        /* `True` and `2.0` are the keys `1` and `2` are, as Python finds them. */
        int64_t v = -1;
        if (args[i].tag == AT_INT) v = args[i].u.i;
        else if (args[i].tag == AT_BOOL) v = args[i].u.b ? 1 : 0;
        else if (args[i].tag == AT_FLOAT && args[i].u.f >= 0.0 &&
                 args[i].u.f < (double)((int64_t)1 << bits) && args[i].u.f == floor(args[i].u.f))
            v = (int64_t)args[i].u.f;
        if (v < 0 || v >= ((int64_t)1 << bits)) {
            AV l = ahs_list_new((size_t)n);
            for (i = 0; i < n; i++) ahs_list_push_move(l, ahs_retain(args[i]));
            return l;
        }
        packed = (packed << bits) | v;
    }
    return ahs_int(packed);
}
AHS_FN AV ahs_f___py_key2(AV a, AV b) {
    AV args[2];
    args[0] = a;
    args[1] = b;
    return ahs_cache_key(args, 2, 31);
}
AHS_FN AV ahs_f___py_key3(AV a, AV b, AV c) {
    AV args[3];
    args[0] = a;
    args[1] = b;
    args[2] = c;
    return ahs_cache_key(args, 3, 20);
}
/* The code point that starts at `p` (at most `n` bytes there) of valid UTF-8, and its length. */
static uint32_t ahs_utf8_at(const unsigned char *p, size_t n, size_t *len) {
    if (p[0] < 0x80 || n < 2) { *len = 1; return p[0]; }
    if (p[0] < 0xE0) { *len = 2; return ((uint32_t)(p[0] & 0x1F) << 6) | (p[1] & 0x3F); }
    if (p[0] < 0xF0 || n < 4) {
        *len = 3;
        return ((uint32_t)(p[0] & 0x0F) << 12) | ((uint32_t)(p[1] & 0x3F) << 6) | (p[2] & 0x3F);
    }
    *len = 4;
    return ((uint32_t)(p[0] & 0x07) << 18) | ((uint32_t)(p[1] & 0x3F) << 12) |
           ((uint32_t)(p[2] & 0x3F) << 6) | (p[3] & 0x3F);
}
/* Python's `str.isspace` of one code point (`python_space` in pyrt.rs). */
static int ahs_py_space(uint32_t c) {
    return (c >= 0x09 && c <= 0x0D) || (c >= 0x1C && c <= 0x20) || c == 0x85 || c == 0xA0 ||
           c == 0x1680 || (c >= 0x2000 && c <= 0x200A) || c == 0x2028 || c == 0x2029 ||
           c == 0x202F || c == 0x205F || c == 0x3000;
}
/* Whether the code point `c` is one of the characters of `set` (`n` bytes of UTF-8). */
static int ahs_in_chars(uint32_t c, const unsigned char *set, size_t n) {
    size_t i = 0, len;
    while (i < n) {
        if (ahs_utf8_at(set + i, n - i, &len) == c) return 1;
        i += len;
    }
    return 0;
}
/* `s.strip(chars)` (`which` 0), `lstrip` (1), `rstrip` (2): `chars` a text or `None` for
   Python's whitespace (`strip` in pyrt.rs). */
static AV ahs_py_strip(AV s, AV chars, int which, const char *method) {
    const unsigned char *p, *set = NULL;
    size_t n, nset = 0, lo = 0, hi, len;
    if (s.tag != AT_STR)
        ahs_fail("AttributeError: '%s' object has no attribute '%s'", ahs_kind_name(s), method);
    if (chars.tag == AT_STR) {
        set = (const unsigned char *)chars.u.s->data;
        nset = chars.u.s->len;
    } else if (chars.tag != AT_UNIT) {
        ahs_fail("TypeError: %s arg must be None or str", method);
    }
    p = (const unsigned char *)s.u.s->data;
    n = s.u.s->len;
    hi = n;
    if (which != 2) {
        while (lo < hi) {
            uint32_t c = ahs_utf8_at(p + lo, hi - lo, &len);
            if (!(set ? ahs_in_chars(c, set, nset) : ahs_py_space(c))) break;
            lo += len;
        }
    }
    if (which != 1) {
        while (hi > lo) {
            size_t at = hi - 1;
            uint32_t c;
            while (at > lo && (p[at] & 0xC0) == 0x80) at--;
            c = ahs_utf8_at(p + at, hi - at, &len);
            if (!(set ? ahs_in_chars(c, set, nset) : ahs_py_space(c))) break;
            hi = at;
        }
    }
    if (lo == 0 && hi == n) return ahs_retain(s);
    return ahs_str_new((const char *)p + lo, hi - lo);
}
AHS_FN AV ahs_f___py_strip(AV s, AV chars) { return ahs_py_strip(s, chars, 0, "strip"); }
AHS_FN AV ahs_f___py_lstrip(AV s, AV chars) { return ahs_py_strip(s, chars, 1, "lstrip"); }
AHS_FN AV ahs_f___py_rstrip(AV s, AV chars) { return ahs_py_strip(s, chars, 2, "rstrip"); }
/* Appends the title (`upper` 2), upper (1) or lower mapping of the code point `cp`, `cl` bytes at byte
   `k` of `s`; `Σ` lowers by the final-sigma rule read in all of `s` (`ahs_case_map`). */
static void ahs_put_case(SB *b, const AStr *s, size_t k, int cl, uint32_t cp, int upper) {
    const uint32_t *m = NULL;
    int i;
    if (cp < 0x80) {
        char c = (char)cp;
        if (upper && c >= 'a' && c <= 'z') c = (char)(c - 32);
        if (!upper && c >= 'A' && c <= 'Z') c = (char)(c + 32);
        sb_putc(b, c);
        return;
    }
    if (!upper && cp == 0x3A3) {
        int final = ahs_ignorable_then_cased(s, k, 0) &&
                    !ahs_ignorable_then_cased(s, k + (size_t)cl, 1);
        sb_put_cp(b, final ? 0x3C2 : 0x3C3);
        return;
    }
    /* `upper` 2: title case, the upper case but for the title table's characters. */
    if (upper == 2) m = ahs_case_lookup(ahs_title_tab, ahs_title_tab_n, cp);
    if (!m)
        m = upper ? ahs_case_lookup(ahs_upper_tab, ahs_upper_tab_n, cp)
                  : ahs_case_lookup(ahs_lower_tab, ahs_lower_tab_n, cp);
    if (!m)
        sb_put_cp(b, cp);
    else
        for (i = 0; i < 3 && m[i]; i++) sb_put_cp(b, m[i]);
}
/* Whether the upper (`up` 1) or lower mapping of `cp` is other characters. */
static int ahs_case_maps(uint32_t cp, int up) {
    if (cp < 0x80) return up ? (cp >= 'a' && cp <= 'z') : (cp >= 'A' && cp <= 'Z');
    /* `Σ` lowers by the final-sigma rule, outside the lower table. */
    if (!up && cp == 0x3A3) return 1;
    return (up ? ahs_case_lookup(ahs_upper_tab, ahs_upper_tab_n, cp)
               : ahs_case_lookup(ahs_lower_tab, ahs_lower_tab_n, cp)) != NULL;
}
/* `s.title()` (`which` 0), `s.swapcase()` (1), `s.capitalize()` (2) (`recase` in pyrt.rs). */
static AV ahs_py_recase(AV s, int which, const char *method) {
    SB b = {NULL, 0, 0};
    size_t k = 0;
    int prev = 0, first = 1;
    if (s.tag != AT_STR)
        ahs_fail("AttributeError: '%s' object has no attribute '%s'", ahs_kind_name(s), method);
    while (k < s.u.s->len) {
        int cl = 1, up;
        uint32_t cp = (unsigned char)s.u.s->data[k];
        if (cp >= 0x80) cp = utf8_decode(s.u.s->data + k, &cl);
        if (which == 0) {
            up = !prev;
        } else if (which == 1) {
            int u = ahs_case_maps(cp, 1), l = ahs_case_maps(cp, 0);
            up = u && !l ? 1 : (l && !u ? 0 : -1);
        } else {
            up = first;
        }
        if (up < 0)
            sb_put_cp(&b, cp);
        else
            ahs_put_case(&b, s.u.s, k, cl, cp, up && which != 1 ? 2 : up);
        prev = cp < 0x80 ? ((cp | 32) >= 'a' && (cp | 32) <= 'z')
                         : ahs_in_ranges(ahs_cased_all_tab, ahs_cased_all_tab_n, cp);
        first = 0;
        k += (size_t)cl;
    }
    return sb_finish(&b);
}
AHS_FN AV ahs_f___py_title(AV s) { return ahs_py_recase(s, 0, "title"); }
AHS_FN AV ahs_f___py_swapcase(AV s) { return ahs_py_recase(s, 1, "swapcase"); }
AHS_FN AV ahs_f___py_capitalize(AV s) { return ahs_py_recase(s, 2, "capitalize"); }
/* `s.istitle()` (`istitle` in pyrt.rs). */
AHS_FN AV ahs_f___py_istitle(AV s) {
    size_t k = 0;
    int prev = 0, cased = 0;
    if (s.tag != AT_STR)
        ahs_fail("AttributeError: '%s' object has no attribute 'istitle'", ahs_kind_name(s));
    while (k < s.u.s->len) {
        int cl = 1, up, low;
        uint32_t cp = (unsigned char)s.u.s->data[k];
        if (cp < 0x80) {
            up = cp >= 'A' && cp <= 'Z';
            low = cp >= 'a' && cp <= 'z';
        } else {
            const uint32_t *t;
            cp = utf8_decode(s.u.s->data + k, &cl);
            t = ahs_case_lookup(ahs_title_tab, ahs_title_tab_n, cp);
            up = ahs_in_ranges(ahs_isupper_tab, ahs_isupper_tab_n, cp) ||
                 (t && t[0] == cp && t[1] == 0);
            low = ahs_in_ranges(ahs_islower_tab, ahs_islower_tab_n, cp);
        }
        if (up || low) {
            if (up == prev) return ahs_bool(0);
            prev = cased = 1;
        } else {
            prev = 0;
        }
        k += (size_t)cl;
    }
    return ahs_bool(cased);
}
/* `s.zfill(n)` (`which` 0, `fill` NULL), `s.center(n, c)` (1), `ljust` (2), `rjust` (3)
   (`pad` in pyrt.rs). */
static AV ahs_py_pad(AV s, AV n, AV fill, int which, const char *method) {
    int64_t width, k, left;
    size_t len, flen = 1, i, at = 0;
    const char *f = "0";
    SB b = {NULL, 0, 0};
    if (s.tag != AT_STR)
        ahs_fail("AttributeError: '%s' object has no attribute '%s'", ahs_kind_name(s), method);
    if (n.tag == AT_INT)
        width = n.u.i;
    else if (n.tag == AT_BOOL)
        width = n.u.b ? 1 : 0;
    else
        ahs_fail("TypeError: '%s' object cannot be interpreted as an integer", ahs_kind_name(n));
    if (which != 0 && fill.tag == AT_UNIT) {
        f = " ";
    } else if (which != 0) {
        size_t c;
        int cl;
        if (fill.tag != AT_STR)
            ahs_fail("TypeError: The fill character must be a unicode character, not %s",
                     ahs_kind_name(fill));
        f = fill.u.s->data;
        flen = fill.u.s->len;
        c = 0;
        if (flen > 0) {
            if ((unsigned char)f[0] < 0x80)
                c = 1;
            else {
                utf8_decode(f, &cl);
                c = (size_t)cl;
            }
        }
        if (flen == 0 || c != flen)
            ahs_fail("TypeError: The fill character must be exactly one character long");
    }
    len = 0;
    for (i = 0; i < s.u.s->len; i++)
        if (((unsigned char)s.u.s->data[i] & 0xC0) != 0x80) len++;
    k = width - (int64_t)len;
    if (k <= 0) return ahs_retain(s);
    if (width > (int64_t)AHS_MAX_BUILT) ahs_fail_built_limit("String too long (%zu bytes)", (size_t)width);
    left = which == 2 ? 0 : (which == 1 ? k / 2 + (k & width & 1) : k);
    if (which == 0 && s.u.s->len > 0 && (s.u.s->data[0] == '-' || s.u.s->data[0] == '+')) {
        sb_putc(&b, s.u.s->data[0]);
        at = 1;
    }
    for (i = 0; i < (size_t)left; i++) sb_put(&b, f, flen);
    sb_put(&b, s.u.s->data + at, s.u.s->len - at);
    for (i = 0; i < (size_t)(k - left); i++) sb_put(&b, f, flen);
    return sb_finish(&b);
}
AHS_FN AV ahs_f___py_zfill(AV s, AV n) { return ahs_py_pad(s, n, ahs_unit(), 0, "zfill"); }
AHS_FN AV ahs_f___py_center(AV s, AV n, AV c) { return ahs_py_pad(s, n, c, 1, "center"); }
AHS_FN AV ahs_f___py_ljust(AV s, AV n, AV c) { return ahs_py_pad(s, n, c, 2, "ljust"); }
AHS_FN AV ahs_f___py_rjust(AV s, AV n, AV c) { return ahs_py_pad(s, n, c, 3, "rjust"); }
/* A list, made a tuple under Python's rules (`tuple_or_list` in pyrt.rs). */
static AV ahs_py_tuple_or_list(AV l) {
    if (ahs_py_order) l.u.l->tuple = 1;
    return l;
}
/* A whole number argument as Python reads it: a `Bool` is 0 or 1. */
static int64_t ahs_py_whole_arg(AV v) {
    if (v.tag == AT_INT) return v.u.i;
    if (v.tag == AT_BOOL) return v.u.b ? 1 : 0;
    ahs_fail("TypeError: '%s' object cannot be interpreted as an integer", ahs_kind_name(v));
}
/* The text a text method is called on. */
static AStr *ahs_py_text_of(AV v, const char *method) {
    if (v.tag != AT_STR)
        ahs_fail("AttributeError: '%s' object has no attribute '%s'", ahs_kind_name(v), method);
    return v.u.s;
}
/* `bisect_left(xs, v)` (`right` 0) and `bisect_right` by Python's `<` (`bisect` in pyrt.rs). */
static AV ahs_py_bisect(AV xs, AV v, int right) {
    size_t lo = 0, hi;
    if (xs.tag != AT_LIST)
        ahs_fail("TypeError: object of type '%s' has no len()", ahs_kind_name(xs));
    hi = xs.u.l->len;
    while (lo < hi) {
        size_t mid = lo + (hi - lo) / 2;
        AV item = xs.u.l->items[mid];
        int before;
        if (item.tag == AT_INT && v.tag == AT_INT)
            before = right ? !(v.u.i < item.u.i) : item.u.i < v.u.i;
        else
            before = right ? !ahs_cmp(AHS_LT, v, item).u.b : ahs_cmp(AHS_LT, item, v).u.b;
        if (before)
            lo = mid + 1;
        else
            hi = mid;
    }
    return ahs_int((int64_t)lo);
}
AHS_FN AV ahs_f___py_bisect_left(AV xs, AV v) { return ahs_py_bisect(xs, v, 0); }
AHS_FN AV ahs_f___py_bisect_right(AV xs, AV v) { return ahs_py_bisect(xs, v, 1); }
/* Python's `divmod(a, b)` (`divmod` in pyrt.rs). */
AHS_FN AV ahs_f___py_divmod(AV a, AV b) {
    AV out, q, m;
    int na = a.tag == AT_INT || a.tag == AT_FLOAT || a.tag == AT_BOOL || a.tag == AT_BIG;
    int nb = b.tag == AT_INT || b.tag == AT_FLOAT || b.tag == AT_BOOL || b.tag == AT_BIG;
    if (!na || !nb)
        ahs_fail("TypeError: unsupported operand type(s) for divmod(): '%s' and '%s'",
                 ahs_kind_name(a), ahs_kind_name(b));
    if ((a.tag == AT_INT || a.tag == AT_BOOL) && (b.tag == AT_INT || b.tag == AT_BOOL)) {
        int64_t x = a.tag == AT_INT ? a.u.i : a.u.b, y = b.tag == AT_INT ? b.u.i : b.u.b;
        if (y == 0) ahs_fail("ZeroDivisionError: integer division or modulo by zero");
        if (!(x == INT64_MIN && y == -1)) {
            int64_t qi = x / y, r = x % y;
            if (r != 0 && ((r < 0) != (y < 0))) {
                qi--;
                r += y;
            }
            out = ahs_list_new(2);
            ahs_list_push_move(out, ahs_int(qi));
            ahs_list_push_move(out, ahs_int(r));
            return ahs_py_tuple_or_list(out);
        }
    }
    if ((b.tag == AT_FLOAT && b.u.f == 0.0) || (b.tag == AT_INT && b.u.i == 0) ||
        (b.tag == AT_BOOL && !b.u.b))
        ahs_fail(a.tag == AT_FLOAT || b.tag == AT_FLOAT
                     ? "ZeroDivisionError: float divmod()"
                     : "ZeroDivisionError: integer division or modulo by zero");
    /* A `Bool` is 0 or 1, and a whole number past 64 bits beside a Float is a Float, as
       Python makes them. */
    if (a.tag == AT_BOOL) a = ahs_int(a.u.b ? 1 : 0);
    if (b.tag == AT_BOOL) b = ahs_int(b.u.b ? 1 : 0);
    if (a.tag == AT_BIG && b.tag == AT_FLOAT) a = ahs_float(big_to_double(a.u.g));
    if (b.tag == AT_BIG && a.tag == AT_FLOAT) b = ahs_float(big_to_double(b.u.g));
    m = ahs_f___py_mod(a, b);
    if (a.tag == AT_FLOAT || b.tag == AT_FLOAT) {
        q = ahs_f___py_fdiv(a, b);
    } else {
        AV d = ahs_arith('-', a, m);
        q = ahs_arith('/', d, b);
        ahs_release(d);
    }
    out = ahs_list_new(2);
    ahs_list_push_move(out, q);
    ahs_list_push_move(out, m);
    return ahs_py_tuple_or_list(out);
}
/* `s.partition(sep)` (`last` 0) and `s.rpartition(sep)` (`partition` in pyrt.rs). */
static AV ahs_py_partition(AV s, AV sep, int last) {
    AStr *t = ahs_py_text_of(s, last ? "rpartition" : "partition");
    const char *hit = NULL, *at;
    AV out;
    if (sep.tag != AT_STR) ahs_fail("TypeError: must be str, not %s", ahs_kind_name(sep));
    if (sep.u.s->len == 0) ahs_fail("ValueError: empty separator");
    out = ahs_list_new(3);
    if (!last) {
        hit = ahs_memmem(t->data, t->len, sep.u.s->data, sep.u.s->len);
    } else {
        size_t k = 0;
        while (k <= t->len &&
               (at = ahs_memmem(t->data + k, t->len - k, sep.u.s->data, sep.u.s->len)) != NULL) {
            hit = at;
            k = (size_t)(at - t->data) + 1;
        }
    }
    if (!hit) {
        if (last) {
            ahs_list_push_move(out, ahs_str_new("", 0));
            ahs_list_push_move(out, ahs_str_new("", 0));
            ahs_list_push_move(out, ahs_retain(s));
        } else {
            ahs_list_push_move(out, ahs_retain(s));
            ahs_list_push_move(out, ahs_str_new("", 0));
            ahs_list_push_move(out, ahs_str_new("", 0));
        }
    } else {
        size_t i = (size_t)(hit - t->data), after = i + sep.u.s->len;
        ahs_list_push_move(out, ahs_str_new(t->data, i));
        ahs_list_push_move(out, ahs_retain(sep));
        ahs_list_push_move(out, ahs_str_new(t->data + after, t->len - after));
    }
    return ahs_py_tuple_or_list(out);
}
AHS_FN AV ahs_f___py_partition(AV s, AV sep) { return ahs_py_partition(s, sep, 0); }
AHS_FN AV ahs_f___py_rpartition(AV s, AV sep) { return ahs_py_partition(s, sep, 1); }
/* `s.replace(a, b, n)` (`replace_n` in pyrt.rs). */
AHS_FN AV ahs_f___py_replace_n(AV s, AV a, AV b, AV n) {
    AStr *t = ahs_py_text_of(s, "replace");
    SB out = {NULL, 0, 0};
    int64_t k;
    size_t most, done = 0, at = 0;
    if (a.tag != AT_STR)
        ahs_fail("TypeError: replace() argument 1 must be str, not %s", ahs_kind_name(a));
    if (b.tag != AT_STR)
        ahs_fail("TypeError: replace() argument 2 must be str, not %s", ahs_kind_name(b));
    k = ahs_py_whole_arg(n);
    most = k < 0 ? (size_t)-1 : (size_t)k;
    if (a.u.s->len == 0) {
        while (at < t->len) {
            size_t step = (size_t)utf8_len((unsigned char)t->data[at]);
            if (done < most) {
                sb_put(&out, b.u.s->data, b.u.s->len);
                done++;
            }
            sb_put(&out, t->data + at, step);
            at += step;
        }
        if (done < most) sb_put(&out, b.u.s->data, b.u.s->len);
        return sb_finish(&out);
    }
    while (done < most) {
        const char *hit = ahs_memmem(t->data + at, t->len - at, a.u.s->data, a.u.s->len);
        if (!hit) break;
        sb_put(&out, t->data + at, (size_t)(hit - (t->data + at)));
        sb_put(&out, b.u.s->data, b.u.s->len);
        at = (size_t)(hit - t->data) + a.u.s->len;
        done++;
    }
    if (done == 0) {
        free(out.p);
        return ahs_retain(s);
    }
    sb_put(&out, t->data + at, t->len - at);
    return sb_finish(&out);
}
/* The byte where the code point before byte `k` of `p` starts. */
static size_t ahs_utf8_back(const char *p, size_t k) {
    do k--;
    while (k > 0 && ((unsigned char)p[k] & 0xC0) == 0x80);
    return k;
}
/* Whether the code point at byte `k` of `t` is Python's whitespace, and its length. */
static int ahs_space_at(const AStr *t, size_t k, size_t *len) {
    return ahs_py_space(ahs_utf8_at((const unsigned char *)t->data + k, t->len - k, len));
}
/* `s.split(sep, n)` (`from_end` 0) and `s.rsplit(sep, n)`: `sep` a text or `None` for
   whitespace (`split_n` in pyrt.rs). */
static AV ahs_py_split_n(AV s, AV sepv, AV n, int from_end) {
    AStr *t = ahs_py_text_of(s, from_end ? "rsplit" : "split");
    AV out;
    int64_t k = ahs_py_whole_arg(n);
    size_t most = k < 0 ? (size_t)-1 : (size_t)k, len, i;
    /* Every argument checked before the list is made: a failure leaves nothing behind. */
    if (sepv.tag != AT_UNIT && sepv.tag != AT_STR)
        ahs_fail("TypeError: must be str or None, not %s", ahs_kind_name(sepv));
    if (sepv.tag == AT_STR && sepv.u.s->len == 0) ahs_fail("ValueError: empty separator");
    out = ahs_list_new(4);
    if (sepv.tag == AT_UNIT) {
        if (!from_end) {
            size_t lo = 0;
            while (lo < t->len && ahs_space_at(t, lo, &len)) lo += len;
            while (lo < t->len) {
                size_t hi = lo;
                if (out.u.l->len == most) {
                    ahs_list_push_move(out, ahs_str_new(t->data + lo, t->len - lo));
                    break;
                }
                while (hi < t->len && !ahs_space_at(t, hi, &len)) hi += len;
                ahs_list_push_move(out, ahs_str_new(t->data + lo, hi - lo));
                lo = hi;
                while (lo < t->len && ahs_space_at(t, lo, &len)) lo += len;
            }
        } else {
            size_t hi = t->len, nparts, a, b;
            while (hi > 0) {
                size_t back = ahs_utf8_back(t->data, hi);
                if (!ahs_space_at(t, back, &len)) break;
                hi = back;
            }
            while (hi > 0) {
                size_t lo = hi;
                if (out.u.l->len == most) {
                    ahs_list_push_move(out, ahs_str_new(t->data, hi));
                    break;
                }
                while (lo > 0) {
                    size_t back = ahs_utf8_back(t->data, lo);
                    if (ahs_space_at(t, back, &len)) break;
                    lo = back;
                }
                ahs_list_push_move(out, ahs_str_new(t->data + lo, hi - lo));
                hi = lo;
                while (hi > 0) {
                    size_t back = ahs_utf8_back(t->data, hi);
                    if (!ahs_space_at(t, back, &len)) break;
                    hi = back;
                }
            }
            nparts = out.u.l->len;
            for (a = 0, b = nparts ? nparts - 1 : 0; a < b; a++, b--) {
                AV x = out.u.l->items[a];
                out.u.l->items[a] = out.u.l->items[b];
                out.u.l->items[b] = x;
            }
        }
        return out;
    }
    if (!from_end) {
        size_t at = 0;
        while (1) {
            const char *hit = out.u.l->len == most ? NULL
                              : ahs_memmem(t->data + at, t->len - at, sepv.u.s->data, sepv.u.s->len);
            if (!hit) {
                ahs_list_push_move(out, ahs_str_new(t->data + at, t->len - at));
                break;
            }
            ahs_list_push_move(out, ahs_str_new(t->data + at, (size_t)(hit - (t->data + at))));
            at = (size_t)(hit - t->data) + sepv.u.s->len;
        }
    } else {
        /* From the end: the last match at or before `end`, as `str::rsplitn` finds it. */
        size_t end = t->len, sl = sepv.u.s->len, a, b, nparts;
        while (1) {
            size_t found = (size_t)-1;
            if (out.u.l->len != most && end >= sl) {
                for (i = end - sl + 1; i-- > 0;)
                    if (memcmp(t->data + i, sepv.u.s->data, sl) == 0) {
                        found = i;
                        break;
                    }
            }
            if (found == (size_t)-1) {
                ahs_list_push_move(out, ahs_str_new(t->data, end));
                break;
            }
            ahs_list_push_move(out, ahs_str_new(t->data + found + sl, end - found - sl));
            end = found;
        }
        nparts = out.u.l->len;
        for (a = 0, b = nparts - 1; a < b; a++, b--) {
            AV x = out.u.l->items[a];
            out.u.l->items[a] = out.u.l->items[b];
            out.u.l->items[b] = x;
        }
    }
    return out;
}
AHS_FN AV ahs_f___py_split(AV s, AV sep, AV n) { return ahs_py_split_n(s, sep, n, 0); }
AHS_FN AV ahs_f___py_rsplit(AV s, AV sep, AV n) { return ahs_py_split_n(s, sep, n, 1); }
/* `s.find(part, start, end)` (`count` 0) and `s.count(...)`, places in characters
   (`find_from` in pyrt.rs). */
static AV ahs_py_find_from(AV s, AV part, AV start, AV end, int count) {
    AStr *t;
    if (count && s.tag == AT_LIST)
        ahs_fail("TypeError: %s.count() takes exactly one argument (%d given)", ahs_kind_name(s),
                 end.tag == AT_UNIT ? 2 : 3);
    t = ahs_py_text_of(s, count ? "count" : "find");
    int64_t n, a, b;
    size_t from, to;
    if (part.tag != AT_STR) ahs_fail("TypeError: must be str, not %s", ahs_kind_name(part));
    n = (int64_t)ahs_str_chars(t);
    a = start.tag == AT_UNIT ? 0 : ahs_py_whole_arg(start);
    if (a < 0) a = a + n < 0 ? 0 : a + n;
    b = end.tag == AT_UNIT ? n : ahs_py_whole_arg(end);
    if (b < 0) b = b + n < 0 ? 0 : b + n;
    if (b > n) b = n;
    if (a > n || b < a) return ahs_int(count ? 0 : -1);
    from = ahs_str_offset(t, (size_t)a);
    to = ahs_str_offset(t, (size_t)b);
    if (count) {
        int64_t c = 0;
        const char *p = t->data + from, *stop = t->data + to, *hit;
        if (part.u.s->len == 0) return ahs_int(b - a + 1);
        while ((hit = ahs_memmem(p, (size_t)(stop - p), part.u.s->data, part.u.s->len)) != NULL) {
            c++;
            p = hit + part.u.s->len;
        }
        return ahs_int(c);
    } else {
        const char *hit = ahs_memmem(t->data + from, to - from, part.u.s->data, part.u.s->len);
        if (!hit) return ahs_int(-1);
        return ahs_int(a + (int64_t)utf8_count(t->data + from, (size_t)(hit - (t->data + from))));
    }
}
AHS_FN AV ahs_f___py_find_from(AV s, AV p, AV a, AV b) { return ahs_py_find_from(s, p, a, b, 0); }
AHS_FN AV ahs_f___py_count_from(AV s, AV p, AV a, AV b) { return ahs_py_find_from(s, p, a, b, 1); }
/* `(a - ((a % k) + k) % k) / k` of a value whose kind is known only when the program runs:
   Python's `a // k` (`floored_div_general` in vm.rs). */
AHS_FN AV ahs_py_floordivk(AV a, int64_t k) {
    AV kv = ahs_int(k), m, d, q;
    if (a.tag == AT_INT) return ahs_int(ahs_i_floordivk(a.u.i, k));
    if (a.tag == AT_FLOAT) return ahs_float(ahs_d_floordiv(a.u.f, (double)k));
    m = ahs_f___py_mod(a, kv);
    d = ahs_arith('-', a, m);
    ahs_release(m);
    q = ahs_arith('/', d, kv);
    ahs_release(d);
    return q;
}
AHS_FN AV ahs_f___py_bxor(AV a, AV b) { return ahs_py_bits('^', a, b); }
AHS_FN AV ahs_f___py_ixor(AV a, AV b) { return ahs_py_bits('^', a, b); }
AHS_FN AV ahs_f___py_iand(AV a, AV b) { return ahs_py_bits('&', a, b); }
AHS_FN AV ahs_m_keys(AV t);
AHS_FN AV ahs_f___py_first_key(AV m) { return ahs_m_keys(m); }

static AV ahs_py_set_minus(AV a, AV b) {
    AV out = ahs_map_new();
    size_t k, pos;
    out.u.m->kind = a.u.m->kind;
    ahs_map_sort(a.u.m);
    if (a.u.m->len / 4 > b.u.m->len) ahs_set_room_for(out.u.m, a.u.m);
    for (k = 0; k < a.u.m->len; k++)
        if (!ahs_map_find(b.u.m, a.u.m->keys[k].u.s, &pos))
            ahs_map_set(out, a.u.m->keys[k], ahs_bool(true));
    return out;
}

/* `__py_set(xs)`, `__py_tuple(xs)`, `__py_what(x)`, `__py_mark(m, kind)` (pyrt.rs). */
AHS_FN AV ahs_f___py_set(AV v) {
    AV out = ahs_map_new();
    size_t k;
    out.u.m->kind = AK_SET;
    if (v.tag == AT_MAP) {
        ahs_map_sort(v.u.m);
        ahs_set_room_for(out.u.m, v.u.m);
        for (k = 0; k < v.u.m->len; k++) ahs_map_set(out, v.u.m->keys[k], ahs_bool(true));
        return out;
    }
    {
        AV items = ahs_iter(v);
        for (k = 0; k < items.u.l->len; k++) ahs_map_insert(out, items.u.l->items[k], ahs_bool(true));
        ahs_release(items);
    }
    return out;
}
AHS_FN AV ahs_f___py_tuple(AV v) {
    AV items, out;
    size_t k;
    if (v.tag == AT_LIST && v.u.l->tuple) return ahs_retain(v);
    items = ahs_iter(v);
    out = ahs_list_new(items.u.l->len);
    for (k = 0; k < items.u.l->len; k++) ahs_list_push_move(out, ahs_retain(items.u.l->items[k]));
    out.u.l->tuple = 1;
    ahs_release(items);
    return out;
}
/* `__py_dictof(pairs)` (pyrt.rs): the map of a list of lists of two or more whose first items
   can be keys, else `false` (nothing made). */
AHS_FN AV ahs_f___py_dictof(AV v) {
    AV out, bad;
    size_t k;
    if (v.tag != AT_LIST) return ahs_bool(false);
    for (k = 0; k < v.u.l->len; k++) {
        AV p = v.u.l->items[k];
        if (p.tag != AT_LIST || p.u.l->len < 2 || !ahs_keyable(p.u.l->items[0], &bad))
            return ahs_bool(false);
    }
    out = ahs_map_new();
    for (k = 0; k < v.u.l->len; k++) {
        AV p = v.u.l->items[k];
        ahs_map_insert(out, p.u.l->items[0], p.u.l->items[1]);
    }
    return out;
}
/* `__py_zipdict(keys, values)` (pyrt.rs): `dict(zip(keys, values))` of two lists whose keys
   can be keys, else `false` (nothing made). */
AHS_FN AV ahs_f___py_zipdict(AV keys, AV vals) {
    AV out, bad;
    size_t k, n;
    if (keys.tag != AT_LIST || vals.tag != AT_LIST) return ahs_bool(false);
    n = keys.u.l->len < vals.u.l->len ? keys.u.l->len : vals.u.l->len;
    for (k = 0; k < n; k++)
        if (!ahs_keyable(keys.u.l->items[k], &bad)) return ahs_bool(false);
    out = ahs_map_new();
    for (k = 0; k < n; k++) ahs_map_insert(out, keys.u.l->items[k], vals.u.l->items[k]);
    return out;
}
AHS_FN AV ahs_f___py_what(AV v) {
    const char *name = ahs_kind_name(v);
    return ahs_str_new(name, strlen(name));
}
AHS_FN AV ahs_f___py_mark(AV m, AV kind) {
    AV out;
    if (m.tag != AT_MAP || kind.tag != AT_STR) ahs_fail("internal: %s is no map", ahs_type_name(m));
    out = ahs_map_copy(m.u.m);
    out.u.m->kind = !strcmp(kind.u.s->data, "Counter") ? AK_COUNTER : AK_FROZEN;
    return out;
}

/* `sys.argv`: the program's path, then its arguments. `ahsare run` names the program's own
   file in AHSARE_ARGV0, as the interpreter shows it. */
AHS_FN AV ahs_f___py_argv(void) {
    AV out = ahs_list_new(ahs_argc > 0 ? (size_t)ahs_argc : 1);
    const char *first = getenv("AHSARE_ARGV0");
    int k;
    for (k = 0; k < ahs_argc; k++) {
        const char *a = (k == 0 && first && *first) ? first : ahs_argv[k];
        ahs_list_push_move(out, ahs_str_new(a, strlen(a)));
    }
    return out;
}

/* Standard input as the interpreter reads it (`read_stdin` in pyrt.rs): 0, all that is left;
   1, one line with its end (empty at the end); 2, one line without its end, an error at the
   end (`input()`). */
AHS_FN AV ahs_f___py_stdin(AV mode_v) {
    int64_t mode = mode_v.tag == AT_INT ? mode_v.u.i : 0;
    const char *what = mode == 2 ? "input()" : "sys.stdin";
    char *buf = NULL;
    size_t len = 0, cap = 0;
    int c;
    AV text;
#ifdef _WIN32
    {
        static int binary = 0;
        if (!binary) _setmode(_fileno(stdin), _O_BINARY);
        binary = 1;
    }
#endif
    /* What the program printed so far is out before it waits for a line. */
    fflush(stdout);
    for (;;) {
        if (mode == 0) {
            size_t got;
            if (cap - len < 4096) {
                cap = cap ? cap * 2 : 8192;
                buf = (char *)ahs_realloc(buf, cap);
            }
            got = fread(buf + len, 1, cap - len, stdin);
            len += got;
            if (got == 0) break;
        } else {
            c = getc(stdin);
            if (c == EOF) break;
            if (len + 1 >= cap) {
                cap = cap ? cap * 2 : 128;
                buf = (char *)ahs_realloc(buf, cap);
            }
            buf[len++] = (char)c;
            if (c == '\n') break;
        }
        if (len > (size_t)AHS_MAX_BUILT * 4) {
            free(buf);
            ahs_fail_built_limit("String too long (more than %zu bytes)", (size_t)AHS_MAX_BUILT * 4);
        }
    }
    if (ferror(stdin)) {
        free(buf);
        ahs_fail("`%s` could not read standard input: %s", what, strerror(errno));
    }
    if (!ahs_utf8_valid((const unsigned char *)buf, len)) {
        free(buf);
        ahs_fail("`%s` could not read standard input: stream did not contain valid UTF-8", what);
    }
    if (mode == 2) {
        if (len == 0) {
            free(buf);
            ahs_fail("`input()`: standard input has no more lines (EOFError)");
        }
        if (buf[len - 1] == '\n') {
            len--;
            if (len && buf[len - 1] == '\r') len--;
        }
    }
    text = ahs_str_new(buf ? buf : "", len);
    free(buf);
    return text;
}

