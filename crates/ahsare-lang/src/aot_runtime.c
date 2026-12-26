/* Ahsare native runtime for dynamically typed programs (lists, strings, maps, models).
 *
 * Embedded verbatim into every C99 translation unit the dynamic AOT backend emits, so a
 * compiled program is one self-contained file with no library to link besides libc/libm.
 * It mirrors the interpreter's semantics: value (copy) semantics for collections, checked
 * Int arithmetic, Rust-compatible number and string rendering, sorted map keys.
 *
 * Memory: every heap value is reference counted. Collections are shared until written and
 * copied on the first write through a shared reference (copy-on-write), which gives the
 * interpreter's value semantics without copying on every assignment. Calling conventions:
 * runtime functions borrow their AV arguments and return owned (+1) results.
 */
#include <errno.h>
#include <math.h>
#include <setjmp.h>
#include <stdarg.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#ifdef _WIN32
#include <fcntl.h>
#include <io.h>
#endif

/* AHSARE_CASE_TABLES: the emitter inserts the Unicode case tables (case_map.rs) here. */

#if defined(__GNUC__) || defined(__clang__)
#define AHS_FN static __attribute__((unused))
#define AHS_NORETURN __attribute__((noreturn))
#else
#define AHS_FN static
#define AHS_NORETURN
#endif

/* Every core (docs/DESIGN_V79.md): what the code of a program changes while it runs (the call
   depth, the `try` handlers, scratch room) is kept per thread, so the functions of a
   comprehension can run on several threads at once. macOS reaches a thread's own values
   through a call (docs/DESIGN_V117.md): there the values used on every call (`AhsHot`) are the
   program's own while it runs on one thread, and each thread's only while threads work.
   `AHS_PAR_OFF` keeps a program on one thread. */
#if defined(AHS_PAR_OFF)
#define AHS_TLS
#define AHS_PAR_OK 0
#else
#define AHS_TLS _Thread_local
#define AHS_PAR_OK 1
#if defined(__APPLE__)
#define AHS_TLS_SLOW 1
#endif
#endif
/* Set while worker threads run: reference counts then change atomically. */
static int ahs_par_on = 0;
/* Set on a worker thread: an error goes to the worker's own handler. */
static AHS_TLS int ahs_in_worker = 0;

typedef enum { AT_UNIT, AT_INT, AT_FLOAT, AT_BOOL, AT_STR, AT_LIST, AT_MAP, AT_MODEL, AT_QTY, AT_BIG } AhsTag;

struct AStr;
struct AList;
struct AMap;
struct AModel;
struct AQty;
struct ABig;

typedef struct AV {
    AhsTag tag;
    union {
        int64_t i;
        double f;
        bool b;
        size_t *rc;
        struct AStr *s;
        struct AList *l;
        struct AMap *m;
        struct AModel *d;
        struct AQty *q;
        struct ABig *g;
    } u;
} AV;

typedef struct AStr {
    size_t rc;
    size_t len;
    /* A text never changes once made, so what is counted once holds: the number of
       characters plus one (0 while not counted), and for a long text that is not all ASCII
       the byte position of every 64th character (NULL while not asked for). */
    size_t chars;
    uint32_t *marks;
    /* Room for this many bytes in `data` (not counting the closing NUL): a text that only
       one value owns grows in place (`ahs_append_place`). */
    size_t cap;
    char data[];
} AStr;

typedef struct AList {
    size_t rc;
    size_t len, cap;
    AV *items;
    /* Slots before `items` in its allocation, left by `pop(0)` (the allocation starts at
       `items - off`; `cap` counts from `items`). So a list used as a queue takes from its
       front without moving what is left. */
    size_t off;
    int tuple; /* one of Python's tuples (docs/DESIGN_V71.md) */
} AList;

/* A map keeps its keys in the order they were added (a removed key's gap taken by the last
   one) and a hash table of their positions, so a
   lookup, a change and a new key each cost the same however large the map is. The order a
   program sees is the bytewise order of the keys: `ahs_map_sort` puts the entries in that
   order before anything reads them in sequence, and `sorted` says they already are. */
typedef struct AMap {
    size_t rc;
    size_t len, cap;
    AV *keys; /* AT_STR values; in bytewise order when `sorted` */
    AV *vals;
    uint32_t *idx; /* positions + 1 by key hash (0: free); NULL until a larger map is searched */
    size_t idx_cap; /* a power of two, at least twice `len` */
    int sorted;
    int kind;    /* what Python has it for: AK_DICT .. */
    size_t room; /* the least size of CPython's table for this set (`room_for` in dict.rs) */
    size_t gone; /* members taken out of a set */
    int settled; /* a set of whole numbers stands in the order CPython walks it */
} AMap;

enum { AK_DICT, AK_SET, AK_FROZEN, AK_COUNTER };
#define AHS_IS_SET(v) ((v).tag == AT_MAP && ((v).u.m->kind == AK_SET || (v).u.m->kind == AK_FROZEN))

typedef struct AModel {
    size_t rc;
    const char *name;
    size_t n;
    const char **names; /* sorted by name */
    AV *vals;
} AModel;

/* A quantity with units: magnitude, exponents of the 7 base dimensions, display label. */
typedef struct AQty {
    size_t rc;
    double raw;
    int dim[7];
    char *label;
} AQty;

static void ahs_map_sort(AMap *m);

#define AHS_IMMORTAL (((size_t)1) << (sizeof(size_t) * 8 - 2))
#define AHS_MAX_BUILT ((size_t)10000000)

/* The shared execution profile (limits.rs). The emitter defines both limits before this file;
 * the fallbacks keep the runtime compilable on its own. */
#if !defined(AHS_TLS_SLOW)
static AHS_TLS int ahs_call_depth = 0;
#endif
#ifndef AHS_MAX_CALL_DEPTH
#define AHS_MAX_CALL_DEPTH 1000
#endif
#ifndef AHS_MAX_LOOP_ITERATIONS
#define AHS_MAX_LOOP_ITERATIONS 10000000
#endif

/* ---------------------------------------------------------------- errors & memory */

/* `try` / `dene` handlers. Programs that use `try` register every owned C slot (locals and
 * temporaries) on a root stack; a runtime error inside a `try` body releases the slots
 * registered after the handler was entered and jumps to the handler with the message. */
typedef struct AhsTry {
    jmp_buf jb;
    struct AhsTry *prev;
    size_t mark;
    int depth;
    int recover_only; /* set by `a else b`: unrecoverable errors pass this handler by */
    AV err;
} AhsTry;
#if defined(AHS_TLS_SLOW)
typedef struct {
    int call_depth;
    AhsTry *try_top;
    AV **roots;
    size_t roots_len, roots_cap;
    int raising_user;
    void *volatile kept;
} AhsHot;
/* The program's thread's values, and while threads work each thread's own. */
static AhsHot ahs_hot_main;
static AHS_TLS AhsHot *ahs_hot_mine;
static inline __attribute__((always_inline, unused)) AhsHot *ahs_hot(void) {
    return __builtin_expect(ahs_par_on, 0) ? ahs_hot_mine : &ahs_hot_main;
}
#define ahs_call_depth (ahs_hot()->call_depth)
#define ahs_try_top (ahs_hot()->try_top)
#define ahs_roots (ahs_hot()->roots)
#define ahs_roots_len (ahs_hot()->roots_len)
#define ahs_roots_cap (ahs_hot()->roots_cap)
#define ahs_raising_user (ahs_hot()->raising_user)
#define ahs_kept (ahs_hot()->kept)
#else
static AHS_TLS AhsTry *ahs_try_top = NULL;
static AHS_TLS AV **ahs_roots = NULL;
static AHS_TLS size_t ahs_roots_len = 0, ahs_roots_cap = 0;
#endif
static AHS_NORETURN void ahs_unwind(AhsTry *h, char *msg, size_t n, int heap);

/* Which errors `a else b` recovers from: the same lists as `error.rs`
   (UNRECOVERABLE_PREFIXES, UNRECOVERABLE_AFTER_NAME; a test compares them). An error the
   program raises itself is always recoverable, whatever its text says. */
static const char *const ahs_unrecoverable_prefixes[] = {
    "Integer overflow",
    "Dimension exponent overflow",
    "Maximum call depth",
    "Loop iteration limit",
    "Evaluation nesting too deep",
    "Nesting too deep",
    "Range size exceeds limit",
    "List would exceed",
    "String too long",
    "JSON nesting too deep",
    "tensor_t158_bench output size overflow",
    "out of memory",
    "file_read failed",
    "file_write failed",
    "Tool run stopped",
    NULL,
};
static const char *const ahs_unrecoverable_after_name[] = {
    " overflowed Int",
    " would build",
    " result too long",
    NULL,
};
#if !defined(AHS_TLS_SLOW)
static AHS_TLS int ahs_raising_user = 0;
#endif
/* Field caches stand in the program's code: per thread, or on macOS shared and left alone
   while threads work (`ahs_q_field_pos`). */
#if defined(AHS_TLS_SLOW)
#define AHS_FC
#else
#define AHS_FC AHS_TLS
#endif

static int ahs_starts_with(const char *m, size_t n, const char *p) {
    size_t k = strlen(p);
    return n >= k && memcmp(m, p, k) == 0;
}

static int ahs_unrecoverable(const char *m, size_t n) {
    const char *const *p;
    size_t i;
    for (p = ahs_unrecoverable_prefixes; *p; p++)
        if (ahs_starts_with(m, n, *p)) return 1;
    if (n == 0 || m[0] != '`') return 0;
    for (i = 1; i < n && m[i] != '`'; i++)
        if (m[i] == ' ') return 0;
    if (i >= n) return 0;
    for (p = ahs_unrecoverable_after_name; *p; p++)
        if (ahs_starts_with(m + i + 1, n - i - 1, *p)) return 1;
    return 0;
}

/* The innermost handler that takes this error, or NULL when none does. */
static AhsTry *ahs_catcher(const char *msg, size_t n) {
    int unrecoverable = !ahs_raising_user && ahs_unrecoverable(msg, n);
    AhsTry *h = ahs_try_top;
    ahs_raising_user = 0;
    while (h && h->recover_only && unrecoverable) h = h->prev;
    return h;
}

/* Ends the process after an error no handler caught. `_Exit` skips exit handlers: the values
   live at the failing point are left to the operating system instead of being reported as leaks
   (a program that succeeds still releases everything it allocated). */
static AHS_NORETURN void ahs_exit_failed(void) {
    fflush(stdout);
    fflush(stderr);
    _Exit(1);
}

/* Called first by every program: on Windows stdout and stderr are switched to binary mode, so
   "\n" is written as one byte as the interpreter writes it (text mode would make it "\r\n"). */
AHS_FN void ahs_start(void) {
#ifdef _WIN32
    _setmode(_fileno(stdout), _O_BINARY);
    _setmode(_fileno(stderr), _O_BINARY);
#endif
}

/* Errors no handler may catch (out of memory, broken runtime invariants). */
AHS_FN AHS_NORETURN void ahs_fatal(const char *msg) {
    fflush(stdout);
    fprintf(stderr, "error: %s\n", msg);
    ahs_exit_failed();
}

/* Fails with the message `msg[0..n)` (heap-allocated; ownership is taken). */
AHS_FN AHS_NORETURN void ahs_fail_msg(char *msg, size_t n) {
    AhsTry *h = ahs_try_top ? ahs_catcher(msg, n) : NULL;
    if (h) ahs_unwind(h, msg, n, 1);
    fflush(stdout);
    fputs("error: ", stderr);
    fwrite(msg, 1, n, stderr);
    fputc('\n', stderr);
    free(msg);
    ahs_exit_failed();
}

AHS_FN AHS_NORETURN void ahs_fail(const char *fmt, ...) {
    va_list ap;
    if (ahs_try_top) {
        char small[256];
        char *buf = small;
        int n;
        va_start(ap, fmt);
        n = vsnprintf(small, sizeof small, fmt, ap);
        va_end(ap);
        if (n < 0) n = 0;
        if ((size_t)n >= sizeof small) {
            buf = (char *)malloc((size_t)n + 1);
            if (!buf) ahs_fatal("out of memory");
            va_start(ap, fmt);
            vsnprintf(buf, (size_t)n + 1, fmt, ap);
            va_end(ap);
        }
        {
            AhsTry *h = ahs_catcher(buf, (size_t)n);
            if (h) ahs_unwind(h, buf, (size_t)n, buf != small);
        }
        fflush(stdout);
        fputs("error: ", stderr);
        fwrite(buf, 1, (size_t)n, stderr);
        fputc('\n', stderr);
        if (buf != small) free(buf);
        ahs_exit_failed();
    }
    fflush(stdout);
    fputs("error: ", stderr);
    va_start(ap, fmt);
    vfprintf(stderr, fmt, ap);
    va_end(ap);
    fputc('\n', stderr);
    ahs_exit_failed();
}

/* A limit only a built program has (the length of a text). The interpreter goes on where a
   built program stops here, so no handler may take the error: a program that caught it would
   print what the interpreter never prints. It ends the run like running out of memory does,
   and `ahsare run` then gives the program to the interpreter (docs/DESIGN_V14.md). */
AHS_FN AHS_NORETURN void ahs_fail_built_limit(const char *fmt, ...) {
    va_list ap;
    /* On a worker the calling thread works the element out again and stops here itself. */
    if (ahs_in_worker) ahs_fail("built limit");
    fflush(stdout);
    fputs("error: ", stderr);
    va_start(ap, fmt);
    vfprintf(stderr, fmt, ap);
    va_end(ap);
    fputc('\n', stderr);
    ahs_exit_failed();
}

AHS_FN void *ahs_alloc(size_t n) {
    void *p = malloc(n ? n : 1);
    if (!p) ahs_fatal("out of memory");
    return p;
}

AHS_FN void *ahs_realloc(void *p, size_t n) {
    void *q = realloc(p, n ? n : 1);
    if (!q) ahs_fatal("out of memory");
    return q;
}

AHS_FN AHS_NORETURN void ahs_loop_limit(void) {
    ahs_fail("Loop iteration limit (%d) exceeded", AHS_MAX_LOOP_ITERATIONS);
}

/* A function used a script-level name before the statement binding it ran. A handler sees the
   interpreter's message for a caught error, an uncaught one prints its diagnostic line. */
AHS_FN AHS_NORETURN void ahs_unknown_symbol(const char *name) {
    if (ahs_try_top) ahs_fail("Unknown symbol: %s", name);
    ahs_fail("unknown symbol `%s`", name);
}

AHS_FN void ahs_enter_call(const char *name) {
    if (++ahs_call_depth > AHS_MAX_CALL_DEPTH)
        ahs_fail("Maximum call depth (%d) exceeded calling `%s`", AHS_MAX_CALL_DEPTH, name);
}

/* ---------------------------------------------------------------- constructors */

AHS_FN AV ahs_unit(void) {
    AV v;
    v.tag = AT_UNIT;
    v.u.i = 0;
    return v;
}
AHS_FN AV ahs_int(int64_t i) {
    AV v;
    v.tag = AT_INT;
    v.u.i = i;
    return v;
}
AHS_FN AV ahs_float(double f) {
    AV v;
    v.tag = AT_FLOAT;
    v.u.f = f;
    return v;
}
AHS_FN AV ahs_bool(bool b) {
    AV v;
    v.tag = AT_BOOL;
    v.u.i = 0;
    v.u.b = b;
    return v;
}

static int ahs_is_heap(AV v) { return v.tag >= AT_STR; }

static void ahs_free_obj(AV v);

/* While threads work (docs/DESIGN_V79.md) counts change one at a time on every core: out of
 * line, so the usual counting stays as short as before. */
static __attribute__((noinline, cold)) void ahs_retain_shared(size_t *rc) {
    __atomic_fetch_add(rc, 1, __ATOMIC_RELAXED);
}
static __attribute__((noinline, cold)) void ahs_release_shared(AV v) {
    if (__atomic_sub_fetch(v.u.rc, 1, __ATOMIC_ACQ_REL) == 0) ahs_free_obj(v);
}

AHS_FN AV ahs_retain(AV v) {
    if (ahs_is_heap(v) && *v.u.rc < AHS_IMMORTAL) {
        if (__builtin_expect(ahs_par_on, 0))
            ahs_retain_shared(v.u.rc);
        else
            (*v.u.rc)++;
    }
    return v;
}

AHS_FN void ahs_release(AV v) {
    if (ahs_is_heap(v) && *v.u.rc < AHS_IMMORTAL) {
        if (__builtin_expect(ahs_par_on, 0))
            ahs_release_shared(v);
        else if (--(*v.u.rc) == 0)
            ahs_free_obj(v);
    }
}

static void ahs_free_obj(AV v) {
    size_t k;
    switch (v.tag) {
    case AT_STR:
        free(v.u.s->marks);
        free(v.u.s);
        break;
    case AT_LIST:
        for (k = 0; k < v.u.l->len; k++) ahs_release(v.u.l->items[k]);
        free(v.u.l->items - v.u.l->off);
        free(v.u.l);
        break;
    case AT_MAP:
        for (k = 0; k < v.u.m->len; k++) {
            ahs_release(v.u.m->keys[k]);
            ahs_release(v.u.m->vals[k]);
        }
        free(v.u.m->keys);
        free(v.u.m->vals);
        free(v.u.m->idx);
        free(v.u.m);
        break;
    case AT_MODEL:
        for (k = 0; k < v.u.d->n; k++) ahs_release(v.u.d->vals[k]);
        free(v.u.d->vals);
        free(v.u.d);
        break;
    case AT_QTY:
        free(v.u.q->label);
        free(v.u.q);
        break;
    case AT_BIG:
        free(v.u.g);
        break;
    default:
        break;
    }
}

/* Stores `v` (borrowed) into `*slot`, releasing what was there. */
AHS_FN void ahs_store(AV *slot, AV v) {
    AV old = *slot;
    *slot = ahs_retain(v);
    ahs_release(old);
}

AHS_FN AV ahs_str_new(const char *p, size_t n) {
    AV v;
    AStr *s;
    if (n > (size_t)AHS_MAX_BUILT * 4) ahs_fail_built_limit("String too long (%zu bytes)", n);
    s = (AStr *)ahs_alloc(sizeof(AStr) + n + 1);
    s->rc = 1;
    s->len = n;
    s->chars = 0;
    s->marks = NULL;
    s->cap = n;
    if (n) memcpy(s->data, p, n);
    s->data[n] = '\0';
    v.tag = AT_STR;
    v.u.s = s;
    return v;
}

/* A text of one character at `p` (`n` bytes). A one-byte (ASCII) character is the same
   immortal text every time, made on first use, so walking a text or indexing it one ASCII
   character at a time allocates nothing. Texts are never changed in place unless their one
   owner holds them (an immortal text has none), so sharing is safe. */
static AV ahs_ascii_char[128];
static AV ahs_str_lit(const char *p, size_t n);
static inline __attribute__((always_inline)) AV ahs_str_char(const char *p, size_t n) {
    unsigned char c = (unsigned char)p[0];
    if (n == 1 && c < 128) {
        if (!ahs_ascii_char[c].u.s) ahs_ascii_char[c] = ahs_str_lit(p, 1);
        return ahs_ascii_char[c];
    }
    return ahs_str_new(p, n);
}

/* Literals live for the whole run; the pool keeps them reachable for leak checkers even when
   the compiler keeps the program's own handle in a register. */
static AStr **ahs_lit_pool = NULL;
static size_t ahs_lit_len = 0, ahs_lit_cap = 0;

static size_t ahs_str_offset(AStr *s, size_t ci);
AHS_FN AV ahs_str_lit(const char *p, size_t n) {
    AV v = ahs_str_new(p, n);
    v.u.s->rc = AHS_IMMORTAL;
    /* What a text counts once is counted now: threads may read a literal at once. */
    (void)ahs_str_offset(v.u.s, 1);
    if (ahs_lit_len == ahs_lit_cap) {
        size_t cap = ahs_lit_cap ? ahs_lit_cap * 2 : 16;
        AStr **pool = (AStr **)realloc(ahs_lit_pool, cap * sizeof(AStr *));
        if (!pool) ahs_fail("out of memory");
        ahs_lit_pool = pool;
        ahs_lit_cap = cap;
    }
    ahs_lit_pool[ahs_lit_len++] = v.u.s;
    return v;
}

static const char *const ahs_dim_names[7] = {"Meter", "Kilogram", "Second", "Ampere",
                                             "Kelvin", "USD",      "Byte"};

AHS_FN AV ahs_qty(double raw, const int dim[7], const char *label) {
    AV v;
    AQty *q = (AQty *)ahs_alloc(sizeof(AQty));
    size_t n = strlen(label);
    q->rc = 1;
    q->raw = raw;
    memcpy(q->dim, dim, sizeof q->dim);
    q->label = (char *)ahs_alloc(n + 1);
    memcpy(q->label, label, n + 1);
    v.tag = AT_QTY;
    v.u.q = q;
    return v;
}

/* `12.5 USD`: the literal's magnitude, dimension exponents and canonical unit name. */
AHS_FN AV ahs_qty_lit(double raw, int d0, int d1, int d2, int d3, int d4, int d5, int d6,
                      const char *label) {
    int dim[7];
    dim[0] = d0;
    dim[1] = d1;
    dim[2] = d2;
    dim[3] = d3;
    dim[4] = d4;
    dim[5] = d5;
    dim[6] = d6;
    return ahs_qty(raw, dim, label);
}

static int ahs_dim_scalar(const int dim[7]) {
    int k;
    for (k = 0; k < 7; k++)
        if (dim[k]) return 0;
    return 1;
}

static int ahs_dim_eq(const int a[7], const int b[7]) { return memcmp(a, b, sizeof(int) * 7) == 0; }

/* `Meter/Second`, `Kilogram*Meter^2/Second^2`, `1/Second` (the interpreter's `format_dim`). */
static void ahs_format_dim(const int dim[7], char *out, size_t cap) {
    size_t len = 0;
    int k, side, any;
    char part[32];
    out[0] = '\0';
    if (ahs_dim_scalar(dim)) {
        snprintf(out, cap, "Scalar");
        return;
    }
    for (side = 0; side < 2; side++) {
        any = 0;
        if (side == 1) {
            int has_den = 0;
            for (k = 0; k < 7; k++)
                if (dim[k] < 0) has_den = 1;
            if (!has_den) break;
            len += (size_t)snprintf(out + len, cap - len, "/");
        }
        for (k = 0; k < 7; k++) {
            int e = side == 0 ? dim[k] : -dim[k];
            if (e <= 0) continue;
            if (e == 1)
                snprintf(part, sizeof part, "%s", ahs_dim_names[k]);
            else
                snprintf(part, sizeof part, "%s^%d", ahs_dim_names[k], e);
            len += (size_t)snprintf(out + len, cap - len, "%s%s", any ? "*" : "", part);
            any = 1;
        }
        if (side == 0 && !any) len += (size_t)snprintf(out + len, cap - len, "1");
    }
}

/* Debug form of the dimension vector, used to order quantities of different dimensions the
   way the interpreter does (`format!("{dim:?}")`). */
static void ahs_dim_debug(const int dim[7], char *out, size_t cap) {
    snprintf(out, cap, "DimVec([%d, %d, %d, %d, %d, %d, %d])", dim[0], dim[1], dim[2], dim[3],
             dim[4], dim[5], dim[6]);
}

static AHS_NORETURN void ahs_dim_mismatch(const int l[7], const int r[7], const char *op) {
    char a[160], b[160];
    ahs_format_dim(l, a, sizeof a);
    ahs_format_dim(r, b, sizeof b);
    ahs_fail("Dimension mismatch: cannot apply `%s` to `%s` and `%s`", op, a, b);
}

AHS_FN AV ahs_list_new(size_t cap) {
    AV v;
    AList *l = (AList *)ahs_alloc(sizeof(AList));
    l->rc = 1;
    l->len = 0;
    l->cap = cap ? cap : 4;
    l->off = 0;
    l->tuple = 0;
    l->items = (AV *)ahs_alloc(sizeof(AV) * l->cap);
    v.tag = AT_LIST;
    v.u.l = l;
    return v;
}

/* Moves the elements back to the start of the allocation, giving the room `pop(0)` left
   to the end. */
static void ahs_list_compact(AList *l) {
    if (l->off) {
        AV *base = l->items - l->off;
        memmove(base, l->items, sizeof(AV) * l->len);
        l->items = base;
        l->cap += l->off;
        l->off = 0;
    }
}

/* Appends `x` (moved: the list takes over the caller's reference). */
AHS_FN void ahs_list_push_move(AV list, AV x) {
    AList *l = list.u.l;
    if (l->len + 1 > AHS_MAX_BUILT) ahs_fail("List would exceed %zu elements", AHS_MAX_BUILT);
    if (l->len == l->cap) ahs_list_compact(l);
    if (l->len == l->cap) {
        l->cap *= 2;
        l->items = (AV *)ahs_realloc(l->items, sizeof(AV) * l->cap);
    }
    l->items[l->len++] = x;
}

AHS_FN AV ahs_map_new(void) {
    AV v;
    AMap *m = (AMap *)ahs_alloc(sizeof(AMap));
    m->rc = 1;
    m->len = 0;
    m->cap = 4;
    m->keys = (AV *)ahs_alloc(sizeof(AV) * m->cap);
    m->vals = (AV *)ahs_alloc(sizeof(AV) * m->cap);
    m->idx = NULL;
    m->idx_cap = 0;
    m->sorted = 1;
    m->kind = AK_DICT;
    m->settled = 0;
    m->room = 8;
    m->gone = 0;
    v.tag = AT_MAP;
    v.u.m = m;
    return v;
}

/* ---------------------------------------------------------------- strings & builders */

typedef struct {
    char *p;
    size_t len, cap;
} SB;

/* Map keys that are no texts (below, with the maps). */
static int ahs_key_plain(const AStr *s);
static int ahs_key_eq(const AStr *a, const AStr *b);
static AV ahs_key_value(AV key);
static const char *ahs_kind_name(AV v);
AHS_FN void ahs_map_insert(AV map, AV key, AV val);
AHS_FN AV ahs_f_sorted(AV v);
static AV ahs_iter(AV v);
static int ahs_keyable(AV v, AV *bad);

static void sb_put(SB *b, const char *s, size_t n) {
    if (b->len + n + 1 > b->cap) {
        size_t nc = b->cap ? b->cap : 32;
        while (nc < b->len + n + 1) nc *= 2;
        b->p = (char *)ahs_realloc(b->p, nc);
        b->cap = nc;
    }
    if (n) memcpy(b->p + b->len, s, n);
    b->len += n;
    b->p[b->len] = '\0';
}
static void sb_puts(SB *b, const char *s) { sb_put(b, s, strlen(s)); }
static void sb_putc(SB *b, char c) { sb_put(b, &c, 1); }
static AV sb_finish(SB *b) {
    AV v;
    if (b->len > (size_t)AHS_MAX_BUILT * 4) {
        /* `ahs_str_new` would stop the program here with the buffer still allocated. */
        size_t n = b->len;
        free(b->p);
        b->p = NULL;
        b->len = b->cap = 0;
        ahs_fail_built_limit("String too long (%zu bytes)", n);
    }
    v = ahs_str_new(b->p ? b->p : "", b->len);
    free(b->p);
    b->p = NULL;
    b->len = b->cap = 0;
    return v;
}

AHS_FN AV ahs_arith(char op, AV a, AV b);
static const char *ahs_type_name(AV v);
/* ---------------------------------------------------------------- whole numbers past 64 bits */

/* A whole number past 64 bits, as the interpreter's `Value::Big` (bigint.rs): Python programs
   only (`ahs_py_order`); Ahsare's own programs stop at 64 bits. Magnitude in base 2^32 limbs,
   least significant first, no leading zero limb; never one that fits in 64 bits (those are
   AT_INT). (docs/DESIGN_V182.md) */
typedef struct ABig {
    size_t rc;
    int neg;
    size_t n;
    uint32_t d[];
} ABig;

static ABig *big_alloc(size_t n) {
    ABig *b = (ABig *)ahs_alloc(sizeof(ABig) + (n ? n : 1) * sizeof(uint32_t));
    b->rc = 1;
    b->neg = 0;
    b->n = n;
    return b;
}

static void big_trim(ABig *b) {
    while (b->n > 0 && b->d[b->n - 1] == 0) b->n--;
    if (b->n == 0) b->neg = 0;
}

/* A magnitude of at most 64 bits fits an Int when it is below 2^63 (or exactly 2^63 and
   negative); then it is one, and the number is freed. */
static AV big_value(ABig *b) {
    AV v;
    big_trim(b);
    if (b->n <= 2) {
        uint64_t m = b->n == 0 ? 0 : (b->n == 1 ? b->d[0] : ((uint64_t)b->d[1] << 32 | b->d[0]));
        if (m <= (uint64_t)INT64_MAX || (b->neg && m == (uint64_t)INT64_MAX + 1)) {
            int64_t i = b->neg ? (int64_t)(0 - m) : (int64_t)m;
            free(b);
            return ahs_int(i);
        }
    }
    v.tag = AT_BIG;
    v.u.g = b;
    return v;
}

/* The digits of an Int or a Big (a new number the caller frees, or `own` for an Int). */
typedef struct {
    int neg;
    size_t n;
    const uint32_t *d;
    uint32_t own[2];
} BigView;

static void big_view(AV v, BigView *w) {
    if (v.tag == AT_BIG) {
        w->neg = v.u.g->neg;
        w->n = v.u.g->n;
        w->d = v.u.g->d;
        return;
    }
    {
        int64_t i = v.tag == AT_BOOL ? (int64_t)v.u.b : v.u.i;
        uint64_t m = i < 0 ? 0 - (uint64_t)i : (uint64_t)i;
        w->neg = i < 0;
        w->own[0] = (uint32_t)m;
        w->own[1] = (uint32_t)(m >> 32);
        w->n = m == 0 ? 0 : (m >> 32 ? 2 : 1);
        w->d = w->own;
    }
}

static int big_cmp_mag(const uint32_t *a, size_t an, const uint32_t *b, size_t bn) {
    size_t k;
    if (an != bn) return an < bn ? -1 : 1;
    for (k = an; k-- > 0;) {
        if (a[k] != b[k]) return a[k] < b[k] ? -1 : 1;
    }
    return 0;
}

/* |a| + |b| or |a| - |b| (|a| >= |b|) into a new number. */
static ABig *big_add_mag(const uint32_t *a, size_t an, const uint32_t *b, size_t bn) {
    ABig *r = big_alloc(an + 1);
    uint64_t carry = 0;
    size_t k;
    for (k = 0; k < an; k++) {
        carry += (uint64_t)a[k] + (k < bn ? b[k] : 0);
        r->d[k] = (uint32_t)carry;
        carry >>= 32;
    }
    r->d[an] = (uint32_t)carry;
    return r;
}
static ABig *big_sub_mag(const uint32_t *a, size_t an, const uint32_t *b, size_t bn) {
    ABig *r = big_alloc(an);
    int64_t borrow = 0;
    size_t k;
    for (k = 0; k < an; k++) {
        int64_t t = (int64_t)a[k] - (k < bn ? b[k] : 0) - borrow;
        borrow = t < 0;
        r->d[k] = (uint32_t)(t + (borrow ? ((int64_t)1 << 32) : 0));
    }
    return r;
}

static AV big_addsub(AV x, AV y, int sub) {
    BigView a, b;
    ABig *r;
    int bneg;
    big_view(x, &a);
    big_view(y, &b);
    bneg = sub ? !b.neg : b.neg;
    if (b.n == 0) bneg = 0;
    if (a.neg == bneg) {
        r = a.n >= b.n ? big_add_mag(a.d, a.n, b.d, b.n) : big_add_mag(b.d, b.n, a.d, a.n);
        r->neg = a.neg;
    } else if (big_cmp_mag(a.d, a.n, b.d, b.n) >= 0) {
        r = big_sub_mag(a.d, a.n, b.d, b.n);
        r->neg = a.neg;
    } else {
        r = big_sub_mag(b.d, b.n, a.d, a.n);
        r->neg = bneg;
    }
    return big_value(r);
}

static AV big_mul(AV x, AV y) {
    BigView a, b;
    ABig *r;
    size_t i, j;
    big_view(x, &a);
    big_view(y, &b);
    r = big_alloc(a.n + b.n);
    memset(r->d, 0, (a.n + b.n) * sizeof(uint32_t));
    for (i = 0; i < a.n; i++) {
        uint64_t carry = 0;
        for (j = 0; j < b.n; j++) {
            uint64_t t = (uint64_t)a.d[i] * b.d[j] + r->d[i + j] + carry;
            r->d[i + j] = (uint32_t)t;
            carry = t >> 32;
        }
        r->d[i + b.n] = (uint32_t)carry;
    }
    r->neg = a.neg != b.neg;
    return big_value(r);
}

/* |a| divided by |b| (b non-zero), quotient and remainder of the magnitudes (Knuth's
   algorithm D in base 2^32). */
static void big_divmod_mag(const uint32_t *a, size_t an, const uint32_t *b, size_t bn, ABig **qo,
                           ABig **ro) {
    ABig *q, *r;
    size_t j, k;
    if (big_cmp_mag(a, an, b, bn) < 0) {
        *qo = big_alloc(0);
        r = big_alloc(an);
        if (an) memcpy(r->d, a, an * sizeof(uint32_t));
        *ro = r;
        return;
    }
    if (bn == 1) {
        uint64_t rem = 0;
        q = big_alloc(an);
        for (k = an; k-- > 0;) {
            uint64_t cur = rem << 32 | a[k];
            q->d[k] = (uint32_t)(cur / b[0]);
            rem = cur % b[0];
        }
        r = big_alloc(1);
        r->d[0] = (uint32_t)rem;
        *qo = q;
        *ro = r;
        return;
    }
    {
        int s = __builtin_clz(b[bn - 1]);
        uint32_t *u = (uint32_t *)ahs_alloc((an + 1) * sizeof(uint32_t));
        uint32_t *v = (uint32_t *)ahs_alloc(bn * sizeof(uint32_t));
        size_t m = an - bn;
        for (k = bn; k-- > 0;) v[k] = (b[k] << s) | (s && k ? b[k - 1] >> (32 - s) : 0);
        u[an] = s ? a[an - 1] >> (32 - s) : 0;
        for (k = an; k-- > 0;) u[k] = (a[k] << s) | (s && k ? a[k - 1] >> (32 - s) : 0);
        q = big_alloc(m + 1);
        for (j = m + 1; j-- > 0;) {
            uint64_t num = (uint64_t)u[j + bn] << 32 | u[j + bn - 1];
            uint64_t qhat = num / v[bn - 1], rhat = num % v[bn - 1];
            int64_t borrow = 0, t;
            uint64_t carry = 0;
            while (qhat >> 32 || qhat * v[bn - 2] > (rhat << 32 | u[j + bn - 2])) {
                qhat--;
                rhat += v[bn - 1];
                if (rhat >> 32) break;
            }
            for (k = 0; k < bn; k++) {
                uint64_t p = qhat * v[k] + carry;
                carry = p >> 32;
                t = (int64_t)u[j + k] - borrow - (int64_t)(uint32_t)p;
                borrow = t < 0;
                u[j + k] = (uint32_t)t;
            }
            t = (int64_t)u[j + bn] - borrow - (int64_t)carry;
            borrow = t < 0;
            u[j + bn] = (uint32_t)t;
            if (borrow) {
                uint64_t c = 0;
                qhat--;
                for (k = 0; k < bn; k++) {
                    c += (uint64_t)u[j + k] + v[k];
                    u[j + k] = (uint32_t)c;
                    c >>= 32;
                }
                u[j + bn] += (uint32_t)c;
            }
            q->d[j] = (uint32_t)qhat;
        }
        r = big_alloc(bn);
        for (k = 0; k < bn; k++) r->d[k] = s ? (u[k] >> s) | (uint32_t)((uint64_t)u[k + 1] << (32 - s)) : u[k];
        free(u);
        free(v);
        *qo = q;
        *ro = r;
    }
}

/* Ahsare's `/` and `%` on whole numbers: quotient toward zero, remainder with the sign of
   the left side (Python's `//` and `%` are made of these by the emitter). */
static AV big_div(AV x, AV y, int want_rem) {
    BigView a, b;
    ABig *q, *r;
    big_view(x, &a);
    big_view(y, &b);
    if (b.n == 0) ahs_fail(want_rem ? "Modulo by zero" : "Division by zero");
    big_divmod_mag(a.d, a.n, b.d, b.n, &q, &r);
    q->neg = a.neg != b.neg;
    r->neg = a.neg;
    if (want_rem) {
        free(q);
        return big_value(r);
    }
    free(r);
    return big_value(q);
}

static int big_cmp(AV x, AV y) {
    BigView a, b;
    int c;
    big_view(x, &a);
    big_view(y, &b);
    if (a.n == 0) a.neg = 0;
    if (b.n == 0) b.neg = 0;
    if (a.neg != b.neg) return a.neg ? -1 : 1;
    c = big_cmp_mag(a.d, a.n, b.d, b.n);
    return a.neg ? -c : c;
}

/* Decimal digits (sign included) into `sb`. */
static void sb_put_big(SB *sb, const ABig *g) {
    uint32_t *t = (uint32_t *)ahs_alloc((g->n ? g->n : 1) * sizeof(uint32_t));
    size_t n = g->n, cap = g->n * 10 + 2, len = 0, k;
    char *out = (char *)ahs_alloc(cap);
    memcpy(t, g->d, g->n * sizeof(uint32_t));
    while (n > 0) {
        uint64_t rem = 0;
        int z;
        for (k = n; k-- > 0;) {
            uint64_t cur = rem << 32 | t[k];
            t[k] = (uint32_t)(cur / 1000000000u);
            rem = cur % 1000000000u;
        }
        while (n > 0 && t[n - 1] == 0) n--;
        for (z = 0; z < 9 && (n > 0 || rem > 0); z++) {
            out[len++] = (char)('0' + rem % 10);
            rem /= 10;
        }
    }
    if (len == 0) out[len++] = '0';
    if (g->neg) sb_putc(sb, '-');
    for (k = len; k-- > 0;) sb_putc(sb, out[k]);
    free(out);
    free(t);
}

/* A whole number from digits already checked (`0-9a-z` below `base`), as a Big when it does
   not fit 64 bits. */
static AV big_from_digits(const char *p, size_t len, int base, int neg) {
    ABig *r = big_alloc(len / 8 + 2);
    size_t k;
    r->n = 0;
    for (k = 0; k < len; k++) {
        uint64_t carry;
        size_t j;
        char c = p[k];
        if (c == '_') continue;
        carry = (uint64_t)(c <= '9' ? c - '0' : c - 'a' + 10);
        for (j = 0; j < r->n; j++) {
            uint64_t t = (uint64_t)r->d[j] * (uint64_t)base + carry;
            r->d[j] = (uint32_t)t;
            carry = t >> 32;
        }
        if (carry) r->d[r->n++] = (uint32_t)carry;
    }
    r->neg = neg;
    return big_value(r);
}

/* Decimal digits with an optional sign (and Python's `_`): `ok` 0 if anything else. */
static AV big_parse(const char *p, size_t len, int *ok) {
    size_t k = 0, j;
    int neg = 0, digits = 0;
    *ok = 0;
    if (k < len && (p[k] == '-' || p[k] == '+')) neg = p[k++] == '-';
    for (j = k; j < len; j++) {
        if (p[j] >= '0' && p[j] <= '9') digits++;
        else if (p[j] != '_' || j == k || j + 1 == len || p[j + 1] == '_') return ahs_int(0);
    }
    if (!digits) return ahs_int(0);
    *ok = 1;
    return big_from_digits(p + k, len - k, 10, neg);
}

/* A Float as a whole number (it is finite and whole), a Big past 64 bits. */
static AV big_from_double(double f) {
    int e;
    double m;
    ABig *r;
    size_t n, k;
    if (f > -9223372036854775808.0 && f < 9223372036854775808.0) return ahs_int((int64_t)f);
    m = frexp(fabs(f), &e); /* fabs(f) = m * 2^e, m in [0.5, 1), e > 63 */
    {
        uint64_t mant = (uint64_t)ldexp(m, 53); /* 53 bits */
        int shift = e - 53;
        n = (size_t)(e / 32) + 2;
        r = big_alloc(n);
        memset(r->d, 0, n * sizeof(uint32_t));
        for (k = 0; k < 53; k++) {
            if (mant >> k & 1) {
                size_t bit = (size_t)shift + k;
                r->d[bit / 32] |= (uint32_t)1 << (bit % 32);
            }
        }
    }
    r->neg = f < 0;
    return big_value(r);
}

/* A Big as the nearest Float, infinite past the largest. */
static double big_to_double_raw(const ABig *g);
static int big_order_num(AV a, AV b);
static double big_to_double_raw(const ABig *g) {
    SB s = {NULL, 0, 0};
    double x;
    sb_put_big(&s, g);
    sb_putc(&s, '\0');
    x = strtod(s.p, NULL);
    free(s.p);
    return x;
}
/* A Big as a Float (correctly rounded, through its digits); Python's OverflowError past the
   largest. */
static double big_to_double(const ABig *g) {
    double x = big_to_double_raw(g);
    if (isinf(x)) ahs_fail("OverflowError: int too large to convert to float");
    return x;
}
/* The order of two numbers where one is a Big (Int, Bool, Float or Big on the other side). */
static int big_order_num(AV a, AV b) {
    if (a.tag == AT_FLOAT || b.tag == AT_FLOAT) {
        double l = a.tag == AT_FLOAT ? a.u.f : big_to_double_raw(a.u.g);
        double r = b.tag == AT_FLOAT ? b.u.f : big_to_double_raw(b.u.g);
        if (a.tag == AT_FLOAT && b.tag != AT_BIG) r = b.tag == AT_INT ? (double)b.u.i : (double)b.u.b;
        if (b.tag == AT_FLOAT && a.tag != AT_BIG) l = a.tag == AT_INT ? (double)a.u.i : (double)a.u.b;
        return l < r ? -1 : (l > r);
    }
    return big_cmp(a, b);
}
/* The sign of an Int or a Big. */
static int ahs_whole_sign(AV v) {
    if (v.tag == AT_BIG) return v.u.g->neg ? -1 : 1;
    return v.u.i < 0 ? -1 : (v.u.i > 0);
}
static int ahs_is_big_pair(AV a, AV b) {
    return (a.tag == AT_BIG && (b.tag == AT_INT || b.tag == AT_BIG || b.tag == AT_FLOAT || b.tag == AT_BOOL)) ||
           (b.tag == AT_BIG && (a.tag == AT_INT || a.tag == AT_FLOAT || a.tag == AT_BOOL));
}

/* `x << n` and `x >> n` (n >= 0) of a whole number by Python's rules: `>>` rounds down. */
static AV big_shift(AV x, int64_t n, int left) {
    BigView a;
    ABig *r;
    size_t limbs = (size_t)(n / 32), k;
    int bits = (int)(n % 32);
    big_view(x, &a);
    if (a.n == 0) return ahs_int(0);
    if (left) {
        if (n > ((int64_t)AHS_MAX_BUILT) * 32) ahs_fail("OverflowError: too many digits in integer");
        r = big_alloc(a.n + limbs + 1);
        memset(r->d, 0, (a.n + limbs + 1) * sizeof(uint32_t));
        for (k = 0; k < a.n; k++) {
            uint64_t t = (uint64_t)a.d[k] << bits;
            r->d[k + limbs] |= (uint32_t)t;
            r->d[k + limbs + 1] |= (uint32_t)(t >> 32);
        }
        r->neg = a.neg;
        return big_value(r);
    }
    {
        int lost = 0;
        if (limbs >= a.n) return ahs_int(a.neg ? -1 : 0);
        for (k = 0; k < limbs; k++) lost |= a.d[k] != 0;
        if (bits && (a.d[limbs] & (((uint32_t)1 << bits) - 1))) lost = 1;
        r = big_alloc(a.n - limbs + 1);
        for (k = 0; k + limbs < a.n; k++) {
            uint64_t lo = a.d[k + limbs], hi = k + limbs + 1 < a.n ? a.d[k + limbs + 1] : 0;
            r->d[k] = (uint32_t)((hi << 32 | lo) >> bits);
        }
        r->n = a.n - limbs;
        r->neg = 0;
        if (a.neg && lost) { /* round toward minus: one more in size */
            AV mag = big_value(r), one = big_addsub(mag, ahs_int(1), 0), out;
            ahs_release(mag);
            out = big_addsub(ahs_int(0), one, 1);
            ahs_release(one);
            return out;
        }
        r->neg = a.neg;
        return big_value(r);
    }
}

/* `&`, `|`, `^` of whole numbers in two's complement, as Python reads them. */
static AV big_bitop(char sign, AV x, AV y) {
    BigView a, b;
    size_t n, k;
    uint32_t *ta, *tb;
    ABig *r;
    int neg;
    big_view(x, &a);
    big_view(y, &b);
    n = (a.n > b.n ? a.n : b.n) + 1;
    ta = (uint32_t *)ahs_alloc(n * sizeof(uint32_t));
    tb = (uint32_t *)ahs_alloc(n * sizeof(uint32_t));
    for (k = 0; k < n; k++) {
        ta[k] = k < a.n ? a.d[k] : 0;
        tb[k] = k < b.n ? b.d[k] : 0;
    }
#define AHS_TWOS(t, neg_)                                                                      \
    if (neg_) {                                                                                \
        uint64_t c_ = 1;                                                                       \
        for (k = 0; k < n; k++) {                                                              \
            c_ += (uint32_t)~t[k];                                                             \
            t[k] = (uint32_t)c_;                                                               \
            c_ >>= 32;                                                                         \
        }                                                                                      \
    }
    AHS_TWOS(ta, a.neg && a.n)
    AHS_TWOS(tb, b.neg && b.n)
    r = big_alloc(n);
    for (k = 0; k < n; k++)
        r->d[k] = sign == '&' ? (ta[k] & tb[k]) : sign == '|' ? (ta[k] | tb[k]) : (ta[k] ^ tb[k]);
    neg = (r->d[n - 1] >> 31) & 1;
    {
        uint32_t *t = r->d;
        AHS_TWOS(t, neg)
    }
#undef AHS_TWOS
    r->neg = neg;
    free(ta);
    free(tb);
    return big_value(r);
}

AHS_FN AV ahs_whole_shift(AV x, AV nv, int left) {
    if ((x.tag != AT_INT && x.tag != AT_BIG && x.tag != AT_BOOL) || nv.tag != AT_INT || nv.u.i < 0)
        ahs_fail("`%s` takes a whole number and a count that is not negative, found %s and %s",
                 left ? "<<" : ">>", ahs_type_name(x), ahs_type_name(nv));
    if (x.tag == AT_BOOL) x = ahs_int(x.u.b);
    if (x.tag == AT_INT && nv.u.i < 63) {
        int64_t a = x.u.i, n = nv.u.i;
        if (!left) return ahs_int(a >> n);
        if (a >= 0 ? a <= (INT64_MAX >> n) : a >= (INT64_MIN >> n))
            return ahs_int((int64_t)((uint64_t)a << n));
    }
    if (x.tag == AT_INT && !left) return ahs_int(x.u.i < 0 ? -1 : 0);
    return big_shift(x, nv.u.i, left);
}

/* `a op b` where one side is a Big or two Ints overflowed, under Python's rules. */
static __attribute__((noinline, cold)) AV ahs_big_arith(char op, AV a, AV b) {
    if (a.tag == AT_FLOAT || b.tag == AT_FLOAT) {
        double l = a.tag == AT_FLOAT ? a.u.f : (a.tag == AT_BIG ? big_to_double(a.u.g) : (double)a.u.i);
        double r = b.tag == AT_FLOAT ? b.u.f : (b.tag == AT_BIG ? big_to_double(b.u.g) : (double)b.u.i);
        /* A whole number by the zero a `.py` program's `/` made a Float: `division by zero`. */
        if (op == '/' && r == 0.0 && a.tag != AT_FLOAT) ahs_fail("Division by zero");
        return ahs_arith(op, ahs_float(l), ahs_float(r));
    }
    switch (op) {
    case '+':
        return big_addsub(a, b, 0);
    case '-':
        return big_addsub(a, b, 1);
    case '*':
        return big_mul(a, b);
    case '/':
        return big_div(a, b, 0);
    default:
        return big_div(a, b, 1);
    }
}

static int utf8_len(unsigned char c) {
    if (c < 0x80) return 1;
    if ((c >> 5) == 0x6) return 2;
    if ((c >> 4) == 0xE) return 3;
    if ((c >> 3) == 0x1E) return 4;
    return 1;
}

static uint32_t utf8_decode(const char *p, int *n) {
    const unsigned char *s = (const unsigned char *)p;
    *n = utf8_len(s[0]);
    switch (*n) {
    case 2:
        return ((uint32_t)(s[0] & 0x1F) << 6) | (s[1] & 0x3F);
    case 3:
        return ((uint32_t)(s[0] & 0x0F) << 12) | ((uint32_t)(s[1] & 0x3F) << 6) | (s[2] & 0x3F);
    case 4:
        return ((uint32_t)(s[0] & 0x07) << 18) | ((uint32_t)(s[1] & 0x3F) << 12) |
               ((uint32_t)(s[2] & 0x3F) << 6) | (s[3] & 0x3F);
    default:
        return s[0];
    }
}

static void sb_put_cp(SB *b, uint32_t cp) {
    char buf[4];
    if (cp < 0x80) {
        buf[0] = (char)cp;
        sb_put(b, buf, 1);
    } else if (cp < 0x800) {
        buf[0] = (char)(0xC0 | (cp >> 6));
        buf[1] = (char)(0x80 | (cp & 0x3F));
        sb_put(b, buf, 2);
    } else if (cp < 0x10000) {
        buf[0] = (char)(0xE0 | (cp >> 12));
        buf[1] = (char)(0x80 | ((cp >> 6) & 0x3F));
        buf[2] = (char)(0x80 | (cp & 0x3F));
        sb_put(b, buf, 3);
    } else {
        buf[0] = (char)(0xF0 | (cp >> 18));
        buf[1] = (char)(0x80 | ((cp >> 12) & 0x3F));
        buf[2] = (char)(0x80 | ((cp >> 6) & 0x3F));
        buf[3] = (char)(0x80 | (cp & 0x3F));
        sb_put(b, buf, 4);
    }
}

static size_t utf8_count(const char *p, size_t n) {
    size_t k, c = 0;
    for (k = 0; k < n; k++)
        if (((unsigned char)p[k] & 0xC0) != 0x80) c++;
    return c;
}

/* Byte offset of character index `ci` (clamped to the end). */
static size_t utf8_offset(const char *p, size_t n, size_t ci) {
    size_t k = 0, c = 0;
    while (k < n && c < ci) {
        k += (size_t)utf8_len((unsigned char)p[k]);
        c++;
    }
    return k > n ? n : k;
}

/* The number of characters of `s`, counted once. */
static size_t ahs_str_chars(AStr *s) {
    if (!s->chars) s->chars = utf8_count(s->data, s->len) + 1;
    return s->chars - 1;
}

#define AHS_MARK 64

/* Byte offset of character `ci` of `s` (clamped to the end): at once for an ASCII text, else
   a walk of at most 63 characters from the nearest mark of a long text. */
static size_t ahs_str_offset(AStr *s, size_t ci) {
    size_t n = ahs_str_chars(s), k, c, m;
    if (n == s->len) return ci < n ? ci : n;
    if (ci >= n) return s->len;
    if (s->len < 4 * AHS_MARK || s->len >= 0xFFFFFFFFu) return utf8_offset(s->data, s->len, ci);
    if (!s->marks) {
        uint32_t *marks = (uint32_t *)ahs_alloc(sizeof(uint32_t) * (n / AHS_MARK + 1));
        for (k = 0, c = 0, m = 0; k < s->len; k += (size_t)utf8_len((unsigned char)s->data[k]), c++)
            if (c % AHS_MARK == 0) marks[m++] = (uint32_t)k;
        s->marks = marks;
    }
    k = s->marks[ci / AHS_MARK];
    return k + utf8_offset(s->data + k, s->len - k, ci % AHS_MARK);
}

/* Rust `char::is_whitespace`. */
static int ahs_is_ws(uint32_t c) {
    return (c >= 0x09 && c <= 0x0D) || c == 0x20 || c == 0x85 || c == 0xA0 || c == 0x1680 ||
           (c >= 0x2000 && c <= 0x200A) || c == 0x2028 || c == 0x2029 || c == 0x202F ||
           c == 0x205F || c == 0x3000;
}

/* ---------------------------------------------------------------- rendering */

static const char *ahs_type_name(AV v) {
    switch (v.tag) {
    case AT_UNIT:
        return "Unit";
    case AT_INT:
    case AT_BIG:
        return "Int";
    case AT_FLOAT:
        return "Float";
    case AT_BOOL:
        return "Bool";
    case AT_STR:
        return "String";
    case AT_LIST:
        return "List";
    case AT_MAP:
        return "Map";
    case AT_QTY:
        return "Quantity";
    default:
        return "Model";
    }
}

/* The significant digits of `%.*e` output, without sign, point or exponent. */
static int float_digit_string(const char *text, char *out) {
    int n = 0;
    for (; *text && *text != 'e'; text++) {
        if (*text >= '0' && *text <= '9') out[n++] = *text;
    }
    return n;
}

/* Does the exact decimal value of `x` lie halfway between two numbers of `nd` significant
 * digits? Then `printf` picks the even neighbour, while the interpreter (Rust's `Display`)
 * picks the larger one; `sb_put_float` follows the interpreter. A cheap look at nine more
 * digits rules nearly every Float out before the exact expansion (at most 767 digits) is
 * printed. */
static bool float_is_halfway(double x, int nd) {
    char text[832], all[800];
    int n, k;
    snprintf(text, sizeof text, "%.*e", nd + 8, x);
    n = float_digit_string(text, all);
    if (all[nd] != '5') return false;
    for (k = nd + 1; k < n; k++) {
        if (all[k] != '0') return false;
    }
    snprintf(text, sizeof text, "%.*e", 780, x);
    n = float_digit_string(text, all);
    if (all[nd] != '5') return false;
    for (k = nd + 1; k < n; k++) {
        if (all[k] != '0') return false;
    }
    return true;
}

/* Are `digits` the first `nd` digits of `x` cut off, that is, did `printf` round a halfway
 * value down? */
static bool float_digits_truncated(double x, const char *digits, int nd) {
    char text[64], all[40];
    snprintf(text, sizeof text, "%.*e", nd, x);
    float_digit_string(text, all);
    return memcmp(all, digits, (size_t)nd) == 0;
}

/* The common case of `sb_put_float`, without any `printf`: a Float whose shortest digits are
 * at most 15 significant ones and at most 22 after the point. For each count `k` of digits
 * after the point, from none up, `m = round(|x| * 10^k)` is the only candidate (below 10^15
 * the rounding interval of `x` is narrower than 10^-k, and the product is off by far less
 * than one half), and `m / 10^k` is the same correctly rounded division a parser does, so
 * when it gives back `x` the decimal reads back to `x`. The first such `k` has the fewest
 * digits, which is what Rust's `Display` prints; the digits are exact, so no halfway
 * question arises. Returns false, writing nothing, when no `k` qualifies. */
static bool sb_put_float_short(SB *b, double x) {
    static const double p10[23] = {1e0,  1e1,  1e2,  1e3,  1e4,  1e5,  1e6,  1e7,
                                   1e8,  1e9,  1e10, 1e11, 1e12, 1e13, 1e14, 1e15,
                                   1e16, 1e17, 1e18, 1e19, 1e20, 1e21, 1e22};
    double a = fabs(x);
    int k;
    for (k = 0; k <= 22; k++) {
        double scaled = a * p10[k];
        double r;
        if (!(scaled < 1e15)) return false;
        r = floor(scaled + 0.5);
        if (r / p10[k] == a) {
            char out[48];
            uint64_t m = (uint64_t)r;
            int n = 0, j;
            /* the digits of m, at least k + 1 of them, written backwards */
            do {
                out[n++] = (char)('0' + (int)(m % 10));
                m /= 10;
            } while (m != 0 || n <= k);
            if (x < 0) sb_putc(b, '-');
            for (j = n - 1; j >= k; j--) sb_putc(b, out[j]);
            if (k > 0) {
                sb_putc(b, '.');
                for (j = k - 1; j >= 0; j--) sb_putc(b, out[j]);
            }
            return true;
        }
    }
    return false;
}

/* Rust `Display` for f64: shortest round-trip digits, never exponent notation. */
static void sb_put_float(SB *b, double x) {
    char buf[64], digits[32];
    int prec, exp10, nd = 0, k;
    char *e;
    if (isnan(x)) {
        sb_puts(b, "NaN");
        return;
    }
    if (isinf(x)) {
        sb_puts(b, x < 0 ? "-inf" : "inf");
        return;
    }
    if (x == 0.0) {
        sb_puts(b, signbit(x) ? "-0" : "0");
        return;
    }
    if (sb_put_float_short(b, x)) return;
    for (prec = 0; prec < 17; prec++) {
        snprintf(buf, sizeof buf, "%.*e", prec, x);
        if (strtod(buf, NULL) == x) break;
    }
    /* buf = [-]d.ddddde[+-]XX */
    e = strchr(buf, 'e');
    exp10 = atoi(e + 1);
    for (k = 0; buf + k < e; k++) {
        if (buf[k] >= '0' && buf[k] <= '9') digits[nd++] = buf[k];
    }
    if (float_is_halfway(x, nd) && float_digits_truncated(x, digits, nd)) digits[nd - 1]++;
    while (nd > 1 && digits[nd - 1] == '0') nd--;
    if (x < 0) sb_putc(b, '-');
    if (exp10 >= 0) {
        for (k = 0; k <= exp10; k++) sb_putc(b, k < nd ? digits[k] : '0');
        if (nd > exp10 + 1) {
            sb_putc(b, '.');
            sb_put(b, digits + exp10 + 1, (size_t)(nd - exp10 - 1));
        }
    } else {
        sb_puts(b, "0.");
        for (k = 0; k < -exp10 - 1; k++) sb_putc(b, '0');
        sb_put(b, digits, (size_t)nd);
    }
}

/* A finite float as JSON, spelt exactly as the interpreter's serde_json (ryu) spells it: the
 * shortest digits that read back to the same double, with a decimal point or an exponent
 * always present, so the value reads back as a Float at every magnitude (1e16 stays a Float,
 * -0.0 keeps its sign). */
static void sb_put_json_float(SB *b, double x) {
    char buf[64], digits[32], tmp[16];
    int prec, exp10 = 0, nd = 0, k, kk, found = 0;
    double a = fabs(x);
    if (x == 0.0) {
        sb_puts(b, signbit(x) ? "-0.0" : "0.0");
        return;
    }
    /* The rule of json_numbers.rs: the fewest digits p for which some p-digit decimal reads
     * back as x; the correctly rounded one (printf rounds exactly, ties to even), else its
     * neighbour on the other side of x. */
    for (prec = 0; prec < 17 && !found; prec++) {
        unsigned long long n = 0, top = 1;
        double v;
        char *e;
        snprintf(buf, sizeof buf, "%.*e", prec, a);
        v = strtod(buf, NULL);
        e = strchr(buf, 'e');
        exp10 = atoi(e + 1);
        nd = 0;
        for (k = 0; buf + k < e; k++) {
            if (buf[k] >= '0' && buf[k] <= '9') digits[nd++] = buf[k];
        }
        if (v == a) {
            found = 1;
            break;
        }
        for (k = 0; k < nd; k++) {
            n = n * 10 + (unsigned long long)(digits[k] - '0');
            top *= 10;
        }
        if (v < a) {
            if (++n == top) {
                n = top / 10;
                exp10++;
            }
        } else if (n == top / 10) {
            n = top - 1;
            exp10--;
        } else {
            n--;
        }
        snprintf(digits, sizeof digits, "%llu", n);
        nd = (int)strlen(digits);
        snprintf(buf, sizeof buf, "%c.%se%d", digits[0], digits + 1, exp10);
        if (strtod(buf, NULL) == a) found = 1;
    }
    if (!found) {
        snprintf(buf, sizeof buf, "%.16e", a);
        exp10 = atoi(strchr(buf, 'e') + 1);
        nd = 0;
        for (k = 0; buf[k] != 'e'; k++) {
            if (buf[k] >= '0' && buf[k] <= '9') digits[nd++] = buf[k];
        }
    }
    while (nd > 1 && digits[nd - 1] == '0') nd--;
    /* value = 0.d1d2...dnd * 10^kk */
    kk = exp10 + 1;
    if (x < 0) sb_putc(b, '-');
    if (nd <= kk && kk <= 16) {
        sb_put(b, digits, (size_t)nd);
        for (k = nd; k < kk; k++) sb_putc(b, '0');
        sb_puts(b, ".0");
    } else if (0 < kk && kk <= 16) {
        sb_put(b, digits, (size_t)kk);
        sb_putc(b, '.');
        sb_put(b, digits + kk, (size_t)(nd - kk));
    } else if (-5 < kk && kk <= 0) {
        sb_puts(b, "0.");
        for (k = 0; k < -kk; k++) sb_putc(b, '0');
        sb_put(b, digits, (size_t)nd);
    } else {
        sb_putc(b, digits[0]);
        if (nd > 1) {
            sb_putc(b, '.');
            sb_put(b, digits + 1, (size_t)(nd - 1));
        }
        snprintf(tmp, sizeof tmp, "e%d", kk - 1);
        sb_puts(b, tmp);
    }
}

static int ahs_in_ranges(const uint32_t (*tab)[2], size_t n, uint32_t c);

/* Rust `{:?}` for strings: from U+00A0 on, the characters `ahs_escaped_tab` lists (combining
   marks, unassigned and invisible ones) are written as `\u{..}`, as the interpreter does. */
static void sb_put_debug_str(SB *b, const char *p, size_t n) {
    size_t k = 0;
    char tmp[16];
    sb_putc(b, '"');
    while (k < n) {
        int cl;
        uint32_t cp = utf8_decode(p + k, &cl);
        switch (cp) {
        case '"':
            sb_puts(b, "\\\"");
            break;
        case '\\':
            sb_puts(b, "\\\\");
            break;
        case '\n':
            sb_puts(b, "\\n");
            break;
        case '\r':
            sb_puts(b, "\\r");
            break;
        case '\t':
            sb_puts(b, "\\t");
            break;
        case 0:
            sb_puts(b, "\\0");
            break;
        default:
            if (cp < 0x20 || cp == 0x7F || (cp >= 0x80 && cp < 0xA0) ||
                (cp >= 0xA0 && ahs_in_ranges(ahs_escaped_tab, ahs_escaped_tab_n, cp))) {
                snprintf(tmp, sizeof tmp, "\\u{%x}", (unsigned)cp);
                sb_puts(b, tmp);
            } else {
                sb_put(b, p + k, (size_t)cl);
            }
        }
        k += (size_t)cl;
    }
    sb_putc(b, '"');
}

static void sb_put_value(SB *b, AV v, int nested) {
    size_t k;
    char tmp[32];
    switch (v.tag) {
    case AT_UNIT:
        sb_puts(b, "()");
        break;
    case AT_INT: {
        /* The digits by hand: `snprintf` was a third of the time of a loop that builds text. */
        uint64_t u = v.u.i < 0 ? (uint64_t)0 - (uint64_t)v.u.i : (uint64_t)v.u.i;
        size_t n = sizeof tmp;
        do {
            tmp[--n] = (char)('0' + u % 10);
            u /= 10;
        } while (u);
        if (v.u.i < 0) tmp[--n] = '-';
        sb_put(b, tmp + n, sizeof tmp - n);
        break;
    }
    case AT_BIG:
        sb_put_big(b, v.u.g);
        break;
    case AT_FLOAT:
        sb_put_float(b, v.u.f);
        break;
    case AT_BOOL:
        sb_puts(b, v.u.b ? "true" : "false");
        break;
    case AT_STR:
        if (nested)
            sb_put_debug_str(b, v.u.s->data, v.u.s->len);
        else
            sb_put(b, v.u.s->data, v.u.s->len);
        break;
    case AT_LIST:
        sb_putc(b, '[');
        for (k = 0; k < v.u.l->len; k++) {
            if (k) sb_puts(b, ", ");
            sb_put_value(b, v.u.l->items[k], 1);
        }
        sb_putc(b, ']');
        break;
    case AT_MAP:
        ahs_map_sort(v.u.m);
        sb_putc(b, '{');
        for (k = 0; k < v.u.m->len; k++) {
            if (k) sb_puts(b, ", ");
            if (ahs_key_plain(v.u.m->keys[k].u.s)) {
                sb_put_debug_str(b, v.u.m->keys[k].u.s->data, v.u.m->keys[k].u.s->len);
            } else {
                AV key = ahs_key_value(v.u.m->keys[k]);
                sb_put_value(b, key, 1);
                ahs_release(key);
            }
            sb_puts(b, ": ");
            sb_put_value(b, v.u.m->vals[k], 1);
        }
        sb_putc(b, '}');
        break;
    case AT_MODEL:
        sb_puts(b, v.u.d->name);
        sb_puts(b, " {");
        for (k = 0; k < v.u.d->n; k++) {
            sb_puts(b, k ? ", " : " ");
            sb_puts(b, v.u.d->names[k]);
            sb_puts(b, ": ");
            sb_put_value(b, v.u.d->vals[k], 1);
        }
        if (v.u.d->n) sb_putc(b, ' ');
        sb_putc(b, '}');
        break;
    case AT_QTY:
        sb_put_float(b, v.u.q->raw == 0.0 ? 0.0 : v.u.q->raw);
        sb_putc(b, ' ');
        sb_puts(b, v.u.q->label);
        break;
    }
}

/* Python's rules (`pyrt.rs`), for a `.py` program built to machine code. */

static int ahs_map_find(AMap *m, const AStr *key, size_t *pos);
AHS_FN void ahs_map_set(AV map, AV key, AV val);

/* `__py_order()`: from here maps are walked in the order their keys came in. */
static int ahs_py_order = 0;
/* The command line `main` was given (`sys.argv`). */
static int ahs_argc = 0;
static char **ahs_argv = NULL;
/* The classes whose objects are equal only to themselves (`OBJECT_CLASSES` in value.rs). */
static AV ahs_object_classes = {0};
static int ahs_object_classes_set = 0;
static AV ahs_by_object(void);
static AV ahs_told_apart(const char *name);
static int ahs_field_at(AModel *d, const AStr *name);
static void ahs_own_equality(const char *name);
static int ahs_any_output;
AHS_FN AV ahs_f___py_order(void) {
    ahs_py_order = 1;
    return ahs_unit();
}

/* A text as Python's `repr` writes it (`python_quote` in pyrt.rs). */
static void sb_put_py_quote(SB *b, const char *p, size_t n) {
    char q = '\'';
    size_t k;
    if (memchr(p, '\'', n) && !memchr(p, '"', n)) q = '"';
    sb_putc(b, q);
    for (k = 0; k < n; k++) {
        unsigned char c = (unsigned char)p[k];
        if (c == '\\')
            sb_puts(b, "\\\\");
        else if (c == '\n')
            sb_puts(b, "\\n");
        else if (c == '\t')
            sb_puts(b, "\\t");
        else if (c == '\r')
            sb_puts(b, "\\r");
        else if (c == (unsigned char)q) {
            sb_putc(b, '\\');
            sb_putc(b, (char)c);
        } else if (c < 0x20 || c == 0x7f) {
            char hex[8];
            snprintf(hex, sizeof hex, "\\x%02x", c);
            sb_puts(b, hex);
        } else
            sb_putc(b, (char)c);
    }
    sb_putc(b, q);
}

/* How many significant digits the exact value of a (finite, positive) has, when it has at
   most 19 and the last is a 5; 0 otherwise (`halfway_digits` in pyrt.rs). a = m * 2^e with
   m odd; a whole number loses its trailing zeros (the fives of m paired with twos). */
static size_t py_float_halfway_digits(double a) {
    const uint64_t limit = 10000000000000000000ULL;
    uint64_t bits, frac, m, v;
    int exp_bits, e, k, j = 0;
    size_t nd = 0;
    memcpy(&bits, &a, sizeof bits);
    exp_bits = (int)((bits >> 52) & 0x7ff);
    frac = bits & ((1ULL << 52) - 1);
    if (exp_bits == 0) {
        m = frac;
        e = -1074;
    } else {
        m = frac | (1ULL << 52);
        e = exp_bits - 1075;
    }
    if (m == 0) return 0;
    while ((m & 1) == 0) {
        m >>= 1;
        e++;
    }
    v = m;
    if (e >= 0) {
        while (j < e && v % 5 == 0) {
            v /= 5;
            j++;
        }
        if (e - j >= 64 || v > (limit >> (e - j))) return 0;
        v <<= e - j;
    } else {
        for (k = 0; k < -e; k++) {
            if (v > limit / 5) return 0;
            v *= 5;
        }
    }
    if (v >= limit || v % 10 != 5) return 0;
    while (v) {
        nd++;
        v /= 10;
    }
    return nd;
}

/* Python's choice between two shortest spellings that read back the same (`to_even` in
   pyrt.rs): when x lies exactly halfway, the one with an even last digit, where Rust's (and
   `sb_put_float`'s) takes the upper one. */
static void py_float_to_even(double a, char *digits, size_t nd, int exp10) {
    char text[64];
    if (nd == 0 || nd > 20 || ((digits[nd - 1] - '0') & 1) == 0) return;
    if (py_float_halfway_digits(a) != nd + 1) return;
    digits[nd - 1]--;
    snprintf(text, sizeof text, "%c.%.*se%d", digits[0], (int)(nd - 1), digits + 1, exp10);
    if (strtod(text, NULL) != a) digits[nd - 1]++;
}

/* A Float as Python's `repr` writes it (`python_float` in pyrt.rs): the shortest digits that
   read back the same, `.0` on a whole number, powers of ten from 1e+16 and below 1e-04. The
   digits are those of `sb_put_float` (Rust's `Display`), laid out again. */
static void sb_put_py_float(SB *b, double x) {
    SB t = {NULL, 0, 0};
    char digits[400];
    size_t k, nd = 0, start;
    int exp10 = 0, seen_point = 0, lead = 1, neg;
    if (isnan(x)) {
        sb_puts(b, "nan");
        return;
    }
    if (isinf(x)) {
        sb_puts(b, x > 0 ? "inf" : "-inf");
        return;
    }
    if (x == 0.0) {
        sb_puts(b, signbit(x) ? "-0.0" : "0.0");
        return;
    }
    sb_put_float(&t, x);
    neg = t.p[0] == '-';
    start = neg ? 1 : 0;
    /* digits without leading zeros; exp10 = the power of ten of the first one */
    {
        int int_digits = 0, zeros_after_point = 0;
        for (k = start; k < t.len; k++) {
            char c = t.p[k];
            if (c == '.') {
                seen_point = 1;
                continue;
            }
            if (lead && c == '0') {
                if (seen_point) zeros_after_point++;
                continue;
            }
            if (!seen_point) int_digits++;
            lead = 0;
            if (nd < sizeof digits) digits[nd++] = c;
        }
        exp10 = int_digits > 0 ? int_digits - 1 : -(zeros_after_point + 1);
    }
    free(t.p);
    while (nd > 1 && digits[nd - 1] == '0') nd--;
    py_float_to_even(fabs(x), digits, nd, exp10);
    if (neg) sb_putc(b, '-');
    if (exp10 >= -4 && exp10 < 16) {
        int point = exp10 + 1;
        if (point <= 0) {
            sb_puts(b, "0.");
            for (k = 0; k < (size_t)(-point); k++) sb_putc(b, '0');
            sb_put(b, digits, nd);
        } else if ((size_t)point >= nd) {
            sb_put(b, digits, nd);
            for (k = nd; k < (size_t)point; k++) sb_putc(b, '0');
            sb_puts(b, ".0");
        } else {
            sb_put(b, digits, (size_t)point);
            sb_putc(b, '.');
            sb_put(b, digits + point, nd - (size_t)point);
        }
    } else {
        char e[16];
        sb_putc(b, digits[0]);
        if (nd > 1) {
            sb_putc(b, '.');
            sb_put(b, digits + 1, nd - 1);
        }
        snprintf(e, sizeof e, "e%c%02d", exp10 < 0 ? '-' : '+', exp10 < 0 ? -exp10 : exp10);
        sb_puts(b, e);
    }
}

/* The fields of each class as it declares them (`__py_lib("order", ...)`, `ORDERS` in
   pysys.rs): a class's record is shown with its fields in that order. */
static AV ahs_py_orders = {0};
static int ahs_py_orders_set = 0;

static AV ahs_py_json_lib(AV args);
static int ahs_py_lib_more(const AStr *op, AList *args, AV *out);

AHS_FN AV ahs_f___py_lib(AV op, AV args) {
    AV out;
    if (op.tag == AT_STR && args.tag == AT_LIST && ahs_py_lib_more(op.u.s, args.u.l, &out))
        return out;
    if (op.tag == AT_STR && op.u.s->len == 4 && memcmp(op.u.s->data, "json", 4) == 0 &&
        args.tag == AT_LIST)
        return ahs_py_json_lib(args);
    if (op.tag == AT_STR && op.u.s->len == 5 && memcmp(op.u.s->data, "order", 5) == 0 &&
        args.tag == AT_LIST && args.u.l->len == 3 && args.u.l->items[0].tag == AT_STR) {
        if (!ahs_py_orders_set) {
            ahs_py_orders = ahs_map_new();
            ahs_py_orders_set = 1;
        }
        ahs_map_set(ahs_py_orders, args.u.l->items[0], args.u.l->items[1]);
        if (args.u.l->items[2].tag != AT_BOOL || args.u.l->items[2].u.b)
            ahs_map_set(ahs_by_object(), args.u.l->items[0], args.u.l->items[2]);
        return ahs_unit();
    }
    ahs_fail("internal: this library operation is not in built programs");
}

static void sb_put_py(SB *b, AV v, int repr);

/* A record as Python's rules show it: `Name(x=1, y=2)`, its fields in their class's order. */
static void sb_put_py_model(SB *b, AV v) {
    size_t k, j, n = v.u.d->n, shown = 0;
    AList *order = NULL;
    char *done;
    if (ahs_py_orders_set) {
        size_t pos;
        AV name = ahs_str_new(v.u.d->name, strlen(v.u.d->name));
        if (ahs_map_find(ahs_py_orders.u.m, name.u.s, &pos) &&
            ahs_py_orders.u.m->vals[pos].tag == AT_LIST)
            order = ahs_py_orders.u.m->vals[pos].u.l;
        ahs_release(name);
    }
    done = (char *)calloc(n ? n : 1, 1);
    sb_puts(b, v.u.d->name);
    sb_putc(b, '(');
    if (order) {
        for (j = 0; j < order->len; j++) {
            AV f = order->items[j];
            if (f.tag != AT_STR) continue;
            for (k = 0; k < n; k++) {
                if (!done[k] && strlen(v.u.d->names[k]) == f.u.s->len &&
                    memcmp(v.u.d->names[k], f.u.s->data, f.u.s->len) == 0) {
                    if (shown++) sb_puts(b, ", ");
                    sb_puts(b, v.u.d->names[k]);
                    sb_putc(b, '=');
                    sb_put_py(b, v.u.d->vals[k], 1);
                    done[k] = 1;
                    break;
                }
            }
        }
    }
    for (k = 0; k < n; k++) {
        if (done[k]) continue;
        if (shown++) sb_puts(b, ", ");
        sb_puts(b, v.u.d->names[k]);
        sb_putc(b, '=');
        sb_put_py(b, v.u.d->vals[k], 1);
    }
    free(done);
    sb_putc(b, ')');
}

/* `ord(c)` and `chr(n)` (pyrt.rs). */
AHS_FN AV ahs_f___py_ord(AV v) {
    int n = 0;
    uint32_t cp;
    if (v.tag != AT_STR) ahs_fail("`ord` needs a text, found %s", ahs_type_name(v));
    if (v.u.s->len == 0) ahs_fail("`ord` needs a text of one character, found one of 0");
    cp = utf8_decode(v.u.s->data, &n);
    if ((size_t)n != v.u.s->len)
        ahs_fail("`ord` needs a text of one character, found one of %zu",
                 utf8_count(v.u.s->data, v.u.s->len));
    return ahs_int((int64_t)cp);
}

AHS_FN AV ahs_f___py_chr(AV v) {
    SB b = {NULL, 0, 0};
    if (v.tag != AT_INT) ahs_fail("`chr` needs an Int, found %s", ahs_type_name(v));
    if (v.u.i < 0 || v.u.i > 0x10FFFF || (v.u.i >= 0xD800 && v.u.i <= 0xDFFF))
        ahs_fail("`chr`: %lld is not a character's number", (long long)v.u.i);
    sb_put_cp(&b, (uint32_t)v.u.i);
    return sb_finish(&b);
}

static void sb_put_py(SB *b, AV v, int repr);
/* `Counter({'a': 3, 'b': 1})`: the most common first. */
static void sb_put_counter(SB *b, AMap *m) {
    char *done = (char *)ahs_alloc(m->len + 1);
    size_t k, n;
    memset(done, 0, m->len + 1);
    sb_puts(b, "Counter(");
    if (m->len) sb_putc(b, '{');
    for (n = 0; n < m->len; n++) {
        size_t best = m->len;
        AV key;
        for (k = 0; k < m->len; k++)
            if (!done[k] && (best == m->len || (m->vals[k].tag == AT_INT && m->vals[best].tag == AT_INT &&
                                                m->vals[k].u.i > m->vals[best].u.i)))
                best = k;
        done[best] = 1;
        if (n) sb_puts(b, ", ");
        key = ahs_key_value(m->keys[best]);
        sb_put_py(b, key, 1);
        ahs_release(key);
        sb_puts(b, ": ");
        sb_put_py(b, m->vals[best], 1);
    }
    if (m->len) sb_putc(b, '}');
    sb_putc(b, ')');
    free(done);
}

/* `v` as Python's `str` (or with `repr`, Python's `repr`) shows it (`python_text`). */
static void sb_put_py(SB *b, AV v, int repr) {
    size_t k;
    switch (v.tag) {
    case AT_UNIT:
        sb_puts(b, "None");
        break;
    case AT_BOOL:
        sb_puts(b, v.u.b ? "True" : "False");
        break;
    case AT_INT:
    case AT_BIG:
        sb_put_value(b, v, 0);
        break;
    case AT_FLOAT:
        sb_put_py_float(b, v.u.f);
        break;
    case AT_STR:
        if (repr)
            sb_put_py_quote(b, v.u.s->data, v.u.s->len);
        else
            sb_put(b, v.u.s->data, v.u.s->len);
        break;
    case AT_LIST:
        sb_putc(b, v.u.l->tuple ? '(' : '[');
        for (k = 0; k < v.u.l->len; k++) {
            if (k) sb_puts(b, ", ");
            sb_put_py(b, v.u.l->items[k], 1);
        }
        if (v.u.l->tuple && v.u.l->len == 1) sb_putc(b, ',');
        sb_putc(b, v.u.l->tuple ? ')' : ']');
        break;
    case AT_MAP:
        ahs_map_sort(v.u.m);
        if (AHS_IS_SET(v)) {
            int frozen = v.u.m->kind == AK_FROZEN;
            if (frozen) sb_puts(b, "frozenset(");
            if (v.u.m->len) {
                sb_putc(b, '{');
                for (k = 0; k < v.u.m->len; k++) {
                    AV key = ahs_key_value(v.u.m->keys[k]);
                    if (k) sb_puts(b, ", ");
                    sb_put_py(b, key, 1);
                    ahs_release(key);
                }
                sb_putc(b, '}');
            } else if (!frozen) {
                sb_puts(b, "set()");
            }
            if (frozen) sb_putc(b, ')');
            break;
        }
        if (v.u.m->kind == AK_COUNTER) {
            sb_put_counter(b, v.u.m);
            break;
        }
        sb_putc(b, '{');
        for (k = 0; k < v.u.m->len; k++) {
            if (k) sb_puts(b, ", ");
            if (ahs_key_plain(v.u.m->keys[k].u.s)) {
                sb_put_py_quote(b, v.u.m->keys[k].u.s->data, v.u.m->keys[k].u.s->len);
            } else {
                AV key = ahs_key_value(v.u.m->keys[k]);
                sb_put_py(b, key, 1);
                ahs_release(key);
            }
            sb_puts(b, ": ");
            sb_put_py(b, v.u.m->vals[k], 1);
        }
        sb_putc(b, '}');
        break;
    case AT_MODEL:
        sb_put_py_model(b, v);
        break;
    default:
        sb_put_value(b, v, repr);
        break;
    }
}

/* `json.dumps` as pyrt.rs and pysys.rs write it (`python_json`, `JsonStyle`). */
typedef struct {
    const char *indent;
    size_t indent_n;
    int has_indent, sort, ascii;
    const char *between, *after;
    size_t between_n, after_n;
} AJsonStyle;

/* A text in double quotes; with `ascii`, every character outside printable ASCII as \uXXXX
   (two for one beyond U+FFFF), as `json_quote` does; without, only the control characters. */
static void ahs_json_quote(SB *b, const char *p, size_t n, int ascii) {
    size_t k = 0;
    char hex[8];
    sb_putc(b, '"');
    while (k < n) {
        unsigned char c = (unsigned char)p[k];
        int len = 1;
        uint32_t cp = c;
        if (c >= 0x80) cp = utf8_decode(p + k, &len);
        switch (cp) {
        case '"': sb_puts(b, "\\\""); break;
        case '\\': sb_puts(b, "\\\\"); break;
        case '\n': sb_puts(b, "\\n"); break;
        case '\t': sb_puts(b, "\\t"); break;
        case '\r': sb_puts(b, "\\r"); break;
        case 8: sb_puts(b, "\\b"); break;
        case 12: sb_puts(b, "\\f"); break;
        default:
            if (cp < 0x20 || (ascii && cp > 0x7e)) {
                if (cp >= 0x10000) {
                    uint32_t v = cp - 0x10000;
                    snprintf(hex, sizeof hex, "\\u%04x", (unsigned)(0xD800 + (v >> 10)));
                    sb_puts(b, hex);
                    snprintf(hex, sizeof hex, "\\u%04x", (unsigned)(0xDC00 + (v & 0x3FF)));
                    sb_puts(b, hex);
                } else {
                    snprintf(hex, sizeof hex, "\\u%04x", (unsigned)cp);
                    sb_puts(b, hex);
                }
            } else {
                sb_put(b, p + k, (size_t)len);
            }
        }
        k += (size_t)len;
    }
    sb_putc(b, '"');
}

static void ahs_json_line(SB *b, const AJsonStyle *st, size_t depth) {
    size_t k;
    if (!st->has_indent) return;
    sb_putc(b, '\n');
    for (k = 0; k < depth; k++) sb_put(b, st->indent, st->indent_n);
}

/* A map's key as `json.dumps` writes it (`json_key`): a text as it is, `true`, `null`, a
   number as text. */
static AV ahs_json_key(AV key) {
    SB b = {NULL, 0, 0};
    AV v;
    if (ahs_key_plain(key.u.s)) return ahs_retain(key);
    v = ahs_key_value(key);
    if (v.tag == AT_BOOL) sb_puts(&b, v.u.b ? "true" : "false");
    else if (v.tag == AT_UNIT) sb_puts(&b, "null");
    else sb_put_py(&b, v, 0);
    ahs_release(v);
    return sb_finish(&b);
}

static const AV *ahs_json_sort_keys;
static int ahs_json_key_cmp(const void *x, const void *y) {
    const AStr *a = ahs_json_sort_keys[*(const size_t *)x].u.s;
    const AStr *b = ahs_json_sort_keys[*(const size_t *)y].u.s;
    size_t n = a->len < b->len ? a->len : b->len;
    int c = memcmp(a->data, b->data, n);
    if (c) return c;
    return a->len < b->len ? -1 : a->len > b->len ? 1 : (*(const size_t *)x < *(const size_t *)y ? -1 : 1);
}

static void ahs_json_write(SB *b, const AJsonStyle *st, AV v, size_t depth) {
    size_t k;
    switch (v.tag) {
    case AT_STR:
        ahs_json_quote(b, v.u.s->data, v.u.s->len, st->ascii);
        return;
    case AT_LIST:
        if (v.u.l->len == 0) break;
        sb_putc(b, '[');
        for (k = 0; k < v.u.l->len; k++) {
            if (k) sb_put(b, st->between, st->between_n);
            ahs_json_line(b, st, depth + 1);
            ahs_json_write(b, st, v.u.l->items[k], depth + 1);
        }
        ahs_json_line(b, st, depth);
        sb_putc(b, ']');
        return;
    case AT_MAP: {
        AMap *m = v.u.m;
        size_t n = m->len, *order;
        AV *keys;
        if (n == 0) break;
        ahs_map_sort(m);
        keys = (AV *)ahs_alloc(sizeof(AV) * n);
        order = (size_t *)ahs_alloc(sizeof(size_t) * n);
        for (k = 0; k < n; k++) {
            keys[k] = ahs_json_key(m->keys[k]);
            order[k] = k;
        }
        if (st->sort) {
            ahs_json_sort_keys = keys;
            qsort(order, n, sizeof(size_t), ahs_json_key_cmp);
        }
        sb_putc(b, '{');
        for (k = 0; k < n; k++) {
            if (k) sb_put(b, st->between, st->between_n);
            ahs_json_line(b, st, depth + 1);
            ahs_json_quote(b, keys[order[k]].u.s->data, keys[order[k]].u.s->len, st->ascii);
            sb_put(b, st->after, st->after_n);
            ahs_json_write(b, st, m->vals[order[k]], depth + 1);
        }
        ahs_json_line(b, st, depth);
        sb_putc(b, '}');
        for (k = 0; k < n; k++) ahs_release(keys[k]);
        free(keys);
        free(order);
        return;
    }
    default:
        break;
    }
    switch (v.tag) {
    case AT_BOOL: sb_puts(b, v.u.b ? "true" : "false"); return;
    case AT_UNIT: sb_puts(b, "null"); return;
    case AT_INT: {
        char num[32];
        snprintf(num, sizeof num, "%lld", (long long)v.u.i);
        sb_puts(b, num);
        return;
    }
    case AT_BIG: sb_put_big(b, v.u.g); return;
    case AT_FLOAT:
        if (isnan(v.u.f)) sb_puts(b, "NaN");
        else if (isinf(v.u.f)) sb_puts(b, v.u.f > 0 ? "Infinity" : "-Infinity");
        else sb_put_py_float(b, v.u.f);
        return;
    case AT_LIST: sb_puts(b, "[]"); return;
    case AT_MAP: sb_puts(b, "{}"); return;
    default:
        free(b->p);
        b->p = NULL;
        ahs_fail("json.dumps cannot write a value of type %s", ahs_type_name(v));
    }
}

static AV ahs_json_dumps(AV v, const AJsonStyle *st) {
    SB b = {NULL, 0, 0};
    ahs_json_write(&b, st, v, 0);
    return sb_finish(&b);
}

/* `json.dumps(v)`. */
AHS_FN AV ahs_f___py_json(AV v) {
    AJsonStyle st = {NULL, 0, 0, 0, 1, ", ", ": ", 2, 2};
    return ahs_json_dumps(v, &st);
}

static const AStr *ahs_json_text(AV v) {
    if (v.tag != AT_STR)
        ahs_fail("TypeError: `json.dumps` needs a text, found %s", ahs_type_name(v));
    return v.u.s;
}

/* `json.dumps(v, indent=, sort_keys=, ensure_ascii=, separators=)`: the list `[v, indent,
   sort_keys, ensure_ascii, separators]` (`"json"` in pysys.rs). */
static AV ahs_py_json_lib(AV args) {
    AJsonStyle st = {NULL, 0, 0, 0, 1, ", ", ": ", 2, 2};
    AList *l = args.u.l;
    AV v = l->len > 0 ? l->items[0] : ahs_unit();
    AV indent = l->len > 1 ? l->items[1] : ahs_unit();
    AV seps = l->len > 4 ? l->items[4] : ahs_unit();
    char spaces[65];
    if (indent.tag == AT_INT) {
        int64_t n = indent.u.i < 0 ? 0 : indent.u.i > 64 ? 64 : indent.u.i;
        memset(spaces, ' ', (size_t)n);
        st.indent = spaces;
        st.indent_n = (size_t)n;
        st.has_indent = 1;
    } else if (indent.tag == AT_STR) {
        st.indent = indent.u.s->data;
        st.indent_n = indent.u.s->len;
        st.has_indent = 1;
    }
    st.sort = l->len > 2 && l->items[2].tag == AT_BOOL && l->items[2].u.b;
    st.ascii = !(l->len > 3 && l->items[3].tag == AT_BOOL && !l->items[3].u.b);
    if (seps.tag == AT_LIST && seps.u.l->len == 2) {
        const AStr *a = ahs_json_text(seps.u.l->items[0]);
        const AStr *k = ahs_json_text(seps.u.l->items[1]);
        st.between = a->data;
        st.between_n = a->len;
        st.after = k->data;
        st.after_n = k->len;
    } else if (st.has_indent) {
        st.between = ",";
        st.between_n = 1;
    }
    return ahs_json_dumps(v, &st);
}

/* What an error's `__init__` set on `self`, found again by the error's message (`KEPT` in
   pysys.rs): the newest 64. */
static AV ahs_kept_msg[64], ahs_kept_fields[64];
static int ahs_kept_n = 0;

/* A text as Rust's `{:?}` writes it, for the words of a missing attribute. */
static void sb_put_debug_quote(SB *b, const AStr *s) {
    size_t k;
    char esc[16];
    sb_putc(b, '"');
    for (k = 0; k < s->len; k++) {
        unsigned char c = (unsigned char)s->data[k];
        switch (c) {
        case '"': sb_puts(b, "\\\""); break;
        case '\\': sb_puts(b, "\\\\"); break;
        case '\n': sb_puts(b, "\\n"); break;
        case '\r': sb_puts(b, "\\r"); break;
        case '\t': sb_puts(b, "\\t"); break;
        case 0: sb_puts(b, "\\0"); break;
        default:
            if (c < 0x20 || c == 0x7f) {
                snprintf(esc, sizeof esc, "\\u{%x}", (unsigned)c);
                sb_puts(b, esc);
            } else {
                sb_putc(b, (char)c);
            }
        }
    }
    sb_putc(b, '"');
}

static int ahs_holds_record(AV v) {
    size_t k;
    switch (v.tag) {
    case AT_MODEL: return 1;
    case AT_LIST:
        for (k = 0; k < v.u.l->len; k++)
            if (ahs_holds_record(v.u.l->items[k])) return 1;
        return 0;
    case AT_MAP:
        for (k = 0; k < v.u.m->len; k++)
            if (ahs_holds_record(v.u.m->vals[k])) return 1;
        return 0;
    default: return 0;
    }
}

/* `dataclasses.asdict(v)`: a record as a map of its fields in its class's order, lists and
   maps walked (`as_dict` in pysys.rs). */
static AV ahs_as_dict(AV v) {
    size_t k, j, n;
    AV out;
    switch (v.tag) {
    case AT_MODEL: {
        AList *order = NULL;
        char *done;
        n = v.u.d->n;
        out = ahs_map_new();
        if (ahs_py_orders_set) {
            size_t pos;
            AV name = ahs_str_new(v.u.d->name, strlen(v.u.d->name));
            if (ahs_map_find(ahs_py_orders.u.m, name.u.s, &pos) &&
                ahs_py_orders.u.m->vals[pos].tag == AT_LIST)
                order = ahs_py_orders.u.m->vals[pos].u.l;
            ahs_release(name);
        }
        done = (char *)calloc(n ? n : 1, 1);
        for (j = 0; order && j < order->len; j++) {
            AV f = order->items[j];
            if (f.tag != AT_STR) continue;
            for (k = 0; k < n; k++) {
                if (!done[k] && strlen(v.u.d->names[k]) == f.u.s->len &&
                    memcmp(v.u.d->names[k], f.u.s->data, f.u.s->len) == 0) {
                    AV key = ahs_str_new(v.u.d->names[k], strlen(v.u.d->names[k]));
                    AV val = ahs_as_dict(v.u.d->vals[k]);
                    ahs_map_set(out, key, val);
                    ahs_release(key);
                    ahs_release(val);
                    done[k] = 1;
                    break;
                }
            }
        }
        for (k = 0; k < n; k++) {
            if (done[k]) continue;
            {
                AV key = ahs_str_new(v.u.d->names[k], strlen(v.u.d->names[k]));
                AV val = ahs_as_dict(v.u.d->vals[k]);
                ahs_map_set(out, key, val);
                ahs_release(key);
                ahs_release(val);
            }
        }
        free(done);
        return out;
    }
    case AT_LIST:
        out = ahs_list_new(v.u.l->len);
        for (k = 0; k < v.u.l->len; k++) ahs_list_push_move(out, ahs_as_dict(v.u.l->items[k]));
        return out;
    case AT_MAP:
        out = ahs_map_new();
        ahs_map_sort(v.u.m);
        for (k = 0; k < v.u.m->len; k++) {
            AV val = ahs_as_dict(v.u.m->vals[k]);
            ahs_map_set(out, v.u.m->keys[k], val);
            ahs_release(val);
        }
        return out;
    default:
        return ahs_retain(v);
    }
}

/* `int(text, base)` (`"int"` in pysys.rs). */
static AV ahs_int_base(AV sv, AV bv) {
    const char *p, *e;
    char buf[160];
    size_t n = 0, k, start;
    int64_t base, b, acc = 0;
    int neg = 0;
    if (sv.tag != AT_STR) ahs_fail("TypeError: `int` needs a text, found %s", ahs_type_name(sv));
    if (bv.tag == AT_INT) base = bv.u.i;
    else if (bv.tag == AT_BOOL) base = bv.u.b;
    else ahs_fail("TypeError: `int` needs a whole number, found %s", ahs_type_name(bv));
    p = sv.u.s->data;
    e = p + sv.u.s->len;
    while (p < e && (*p == ' ' || (*p >= '\t' && *p <= '\r'))) p++;
    while (e > p && (e[-1] == ' ' || (e[-1] >= '\t' && e[-1] <= '\r'))) e--;
    for (; p < e && n < sizeof buf - 1; p++) {
        char c = *p;
        if (c == '_') continue;
        if (c >= 'A' && c <= 'Z') c = (char)(c - 'A' + 'a');
        buf[n++] = c;
    }
    if (p < e) goto bad;
    buf[n] = 0;
    start = 0;
    if (n && buf[0] == '-') {
        neg = 1;
        start = 1;
    } else if (n && buf[0] == '+') {
        start = 1;
    }
#define AHS_LEAD(x) (n - start >= 2 && buf[start] == '0' && buf[start + 1] == (x))
    if (base == 0) {
        if (AHS_LEAD('x')) b = 16, start += 2;
        else if (AHS_LEAD('b')) b = 2, start += 2;
        else if (AHS_LEAD('o')) b = 8, start += 2;
        else b = 10;
    } else if (base == 16 || base == 2 || base == 8) {
        b = base;
        if (AHS_LEAD(base == 16 ? 'x' : base == 2 ? 'b' : 'o')) start += 2;
    } else if (base >= 2 && base <= 36) {
        b = base;
    } else {
        ahs_fail("ValueError: int() base must be >= 2 and <= 36, or 0");
    }
#undef AHS_LEAD
    if (start >= n) goto bad;
    for (k = start; k < n; k++) {
        int d;
        char c = buf[k];
        if (c >= '0' && c <= '9') d = c - '0';
        else if (c >= 'a' && c <= 'z') d = c - 'a' + 10;
        else goto bad;
        if (d >= b) goto bad;
        if (__builtin_mul_overflow(acc, b, &acc) ||
            (neg ? __builtin_sub_overflow(acc, (int64_t)d, &acc)
                 : __builtin_add_overflow(acc, (int64_t)d, &acc))) {
            size_t j;
            for (j = k + 1; j < n; j++) {
                char cj = buf[j];
                int dj = cj >= '0' && cj <= '9' ? cj - '0' : cj >= 'a' && cj <= 'z' ? cj - 'a' + 10 : 99;
                if (dj >= b) goto bad;
            }
            return big_from_digits(buf + start, n - start, (int)b, neg);
        }
    }
    return ahs_int(acc);
bad:
    ahs_fail("ValueError: invalid literal for int() with base %lld: '%.*s'", (long long)base,
             (int)sv.u.s->len, sv.u.s->data);
}

static const AStr *ahs_lib_text(AV v, const char *what) {
    if (v.tag != AT_STR) ahs_fail("TypeError: `%s` needs a text, found %s", what, ahs_type_name(v));
    return v.u.s;
}

/* The one character of a CSV option, or a stop with Python's words. */
static uint32_t ahs_csv_char(const AStr *s, const char *what) {
    int n = 0;
    uint32_t c;
    if (s->len == 0) ahs_fail("TypeError: \"%s\" must be a 1-character string", what);
    c = utf8_decode(s->data, &n);
    if ((size_t)n != s->len) ahs_fail("TypeError: \"%s\" must be a 1-character string", what);
    return c;
}

/* The rows of a CSV text as `csv.reader` gives them (`csv_parse` in pysys.rs). */
static AV ahs_csv_parse(const AStr *src, const AStr *delim_s, const AStr *quote_s) {
    uint32_t delim = ahs_csv_char(delim_s, "delimiter"), quote = ahs_csv_char(quote_s, "quotechar");
    AV rows = ahs_list_new(0), row = ahs_list_new(0);
    SB field = {NULL, 0, 0};
    int quoted = 0, started = 0;
    size_t k = 0;
    while (k < src->len) {
        int n = 1;
        uint32_t c = (unsigned char)src->data[k];
        if (c >= 0x80) c = utf8_decode(src->data + k, &n);
        if (quoted) {
            if (c == quote) {
                int m = 1;
                uint32_t next = k + (size_t)n < src->len ? (unsigned char)src->data[k + n] : 0;
                if (next >= 0x80) next = utf8_decode(src->data + k + n, &m);
                if (k + (size_t)n < src->len && next == quote) {
                    sb_put(&field, src->data + k, (size_t)n);
                    k += (size_t)(n + m);
                    continue;
                }
                quoted = 0;
            } else {
                sb_put(&field, src->data + k, (size_t)n);
            }
        } else if (c == quote && field.len == 0) {
            quoted = 1;
            started = 1;
        } else if (c == delim) {
            ahs_list_push_move(row, sb_finish(&field));
            started = 1;
        } else if (c == '\n' || c == '\r') {
            if (c == '\r' && k + 1 < src->len && src->data[k + 1] == '\n') k++;
            if (started) ahs_list_push_move(row, sb_finish(&field));
            ahs_list_push_move(rows, row);
            row = ahs_list_new(0);
            started = 0;
        } else {
            sb_put(&field, src->data + k, (size_t)n);
            started = 1;
        }
        k += (size_t)n;
    }
    if (started) {
        ahs_list_push_move(row, sb_finish(&field));
        ahs_list_push_move(rows, row);
    } else {
        free(field.p);
        ahs_release(row);
    }
    return rows;
}

static int ahs_has_bytes(const char *p, size_t n, const char *q, size_t m) {
    size_t k;
    if (m == 0) return 1;
    for (k = 0; k + m <= n; k++)
        if (memcmp(p + k, q, m) == 0) return 1;
    return 0;
}

/* One row as `csv.writer` writes it, without the line end (`csv_line` in pysys.rs). */
static AV ahs_csv_line(AV row, const AStr *delim, int64_t quoting) {
    SB out = {NULL, 0, 0};
    size_t k, n;
    if (row.tag != AT_LIST) ahs_fail("TypeError: a CSV row is a list, found %s", ahs_type_name(row));
    n = row.u.l->len;
    for (k = 0; k < n; k++) {
        AV f = row.u.l->items[k];
        SB shown = {NULL, 0, 0};
        int number = f.tag == AT_INT || f.tag == AT_FLOAT, needs;
        const char *p;
        size_t len;
        if (k) sb_put(&out, delim->data, delim->len);
        if (f.tag != AT_UNIT) sb_put_py(&shown, f, 0);
        p = shown.p ? shown.p : "";
        len = shown.len;
        needs = memchr(p, '"', len) || memchr(p, '\n', len) || memchr(p, '\r', len) ||
                ahs_has_bytes(p, len, delim->data, delim->len) || (n == 1 && len == 0);
        if (quoting != 3 && (needs || quoting == 1 || (quoting == 2 && !number))) {
            size_t j;
            sb_putc(&out, '"');
            for (j = 0; j < len; j++) {
                if (p[j] == '"') sb_putc(&out, '"');
                sb_putc(&out, p[j]);
            }
            sb_putc(&out, '"');
        } else {
            sb_put(&out, p, len);
        }
        free(shown.p);
    }
    return sb_finish(&out);
}

AHS_FN void ahs_two_prod(double a, double b, double *prod, double *err);

/* Python's format language for `format(x, spec)` and `f"{x:spec}"` beyond the language's own
   `{x:.2f}` (`__py_lib("fmt", ...)`, pyfmt.rs): fill and alignment, a sign, `#`, `0`, a
   width, `,` or `_` between groups, places, and the kinds b c d e E f F g G n o s x X %.
   Every step writes into buffers on the stack, so one formatted value costs one allocation,
   the text it gives. */
typedef struct {
    const char *fill;
    size_t fill_len;
    char align, sign, group, kind;
    int alternate, has_places;
    /* a sign written (`-` too); `z`; `0` with no alignment; both `,` and `_` */
    int sign_given, no_neg_zero, zero, both_groups;
    size_t width, places;
} PySpec;

/* A text being built: on the stack while it is short, on the heap after. */
typedef struct {
    char *p;
    size_t len, cap;
    char small[1024];
} FB;

static void fb_init(FB *b) {
    b->p = b->small;
    b->len = 0;
    b->cap = sizeof b->small;
}

static void fb_room(FB *b, size_t more) {
    size_t need = b->len + more + 1;
    if (need <= b->cap) return;
    while (b->cap < need) b->cap *= 2;
    if (b->p == b->small) {
        char *heap = (char *)malloc(b->cap);
        if (!heap) ahs_fail("out of memory");
        memcpy(heap, b->small, b->len);
        b->p = heap;
    } else {
        b->p = (char *)realloc(b->p, b->cap);
        if (!b->p) ahs_fail("out of memory");
    }
}

static void fb_put(FB *b, const char *s, size_t n) {
    fb_room(b, n);
    memcpy(b->p + b->len, s, n);
    b->len += n;
    b->p[b->len] = '\0';
}

static void fb_puts(FB *b, const char *s) { fb_put(b, s, strlen(s)); }

static void fb_putc(FB *b, char c) { fb_put(b, &c, 1); }

static void fb_free(FB *b) {
    if (b->p != b->small) free(b->p);
    fb_init(b);
}

static AV fb_finish(FB *b) {
    AV v;
    if (b->len > (size_t)AHS_MAX_BUILT * 4) {
        size_t n = b->len;
        fb_free(b);
        ahs_fail_built_limit("String too long (%zu bytes)", n);
    }
    v = ahs_str_new(b->p, b->len);
    fb_free(b);
    return v;
}

static int py_fmt_is_align(char c) { return c == '<' || c == '>' || c == '^' || c == '='; }

/* Digits at `*i`: -1 for none, -2 for more than `limit`. */
static long py_fmt_digits(const char *s, size_t n, size_t *i, long limit) {
    size_t start = *i;
    long v = 0;
    while (*i < n && s[*i] >= '0' && s[*i] <= '9') {
        if (v <= limit) v = v * 10 + (s[*i] - '0');
        (*i)++;
    }
    if (*i == start) return -1;
    return v > limit ? -2 : v;
}

static int py_spec_read(const char *s, size_t n, PySpec *p) {
    size_t i = 0, first = n ? (size_t)utf8_len((unsigned char)s[0]) : 0;
    long w;
    int fill_given = 0;
    memset(p, 0, sizeof *p);
    p->fill = " ";
    p->fill_len = 1;
    p->sign = '-';
    if (first && first < n && py_fmt_is_align(s[first])) {
        p->fill = s;
        p->fill_len = first;
        fill_given = 1;
        p->align = s[first];
        i = first + 1;
    } else if (n && py_fmt_is_align(s[0])) {
        p->align = s[0];
        i = 1;
    }
    if (i < n && (s[i] == '+' || s[i] == '-' || s[i] == ' ')) {
        p->sign = s[i++];
        p->sign_given = 1;
    }
    if (i < n && s[i] == 'z') {
        p->no_neg_zero = 1;
        i++;
    }
    if (i < n && s[i] == '#') {
        p->alternate = 1;
        i++;
    }
    /* As CPython reads it: `0` is the fill when none is written, and with no alignment a
       number's zeros go after its sign. */
    if (i < n && s[i] == '0' && !fill_given) {
        p->fill = "0";
        p->fill_len = 1;
        p->zero = !p->align;
        i++;
    }
    w = py_fmt_digits(s, n, &i, 10000);
    if (w == -2) return 0;
    p->width = w < 0 ? 0 : (size_t)w;
    if (i < n && (s[i] == ',' || s[i] == '_')) {
        p->group = s[i++];
        if (i < n && (s[i] == ',' || s[i] == '_')) {
            p->both_groups = 1;
            i++;
        }
    }
    if (i < n && s[i] == '.') {
        i++;
        w = py_fmt_digits(s, n, &i, 340);
        if (w < 0) return 0;
        p->has_places = 1;
        p->places = (size_t)w;
    }
    /* Any one character is a kind here; whether the value takes it is asked later. */
    if (i < n) {
        if (!s[i] || (unsigned char)s[i] >= 128) return 0;
        p->kind = s[i++];
    }
    return i == n;
}

static int py_spec_fill_zero(const PySpec *p) {
    return p->fill_len == 1 && p->fill[0] == '0' && (p->align == '=' || (!p->align && p->zero));
}

/* `sign` and `body` at the width; the sign stays in front of a fill that goes between. */
static AV py_fmt_pad(const PySpec *p, const char *sign, const char *body, size_t body_len,
                     char deflt) {
    FB out;
    size_t sign_len = strlen(sign), have = sign_len + utf8_count(body, body_len), gap, k, left;
    char align = p->align ? p->align : (deflt == '>' && p->zero) ? '=' : deflt;
    gap = p->width > have ? p->width - have : 0;
    if (!gap && !sign_len) return ahs_str_new(body, body_len);
    fb_init(&out);
    left = align == '<' ? 0 : align == '^' ? gap / 2 : align == '=' ? 0 : gap;
    for (k = 0; k < left; k++) fb_put(&out, p->fill, p->fill_len);
    fb_put(&out, sign, sign_len);
    if (align == '=')
        for (k = 0; k < gap; k++) fb_put(&out, p->fill, p->fill_len);
    fb_put(&out, body, body_len);
    if (align != '=')
        for (k = left; k < gap; k++) fb_put(&out, p->fill, p->fill_len);
    return fb_finish(&out);
}

static const char *py_fmt_sign(const PySpec *p, int negative) {
    if (negative) return "-";
    return p->sign == '+' ? "+" : p->sign == ' ' ? " " : "";
}

/* `digits` with the group mark every `every` digits, led by zeros up to `room` where the
   format fills with zeros. */
static void py_fmt_grouped(const PySpec *p, const char *digits, size_t n, size_t every,
                           size_t room, FB *out) {
    size_t lead = 0, total, k;
    if (!p->group) {
        fb_put(out, digits, n);
        return;
    }
    if (py_spec_fill_zero(p)) {
        for (;;) {
            total = n + lead;
            if (total + (total - 1) / every >= room) break;
            lead++;
        }
    }
    total = n + lead;
    for (k = 0; k < total; k++) {
        if (k > 0 && (total - k) % every == 0) fb_putc(out, p->group);
        fb_putc(out, k < lead ? '0' : digits[k - lead]);
    }
}

static void py_fmt_unknown(const char *spec, size_t n, const char *of) {
    ahs_fail("ValueError: Unknown format code '%c' for object of type '%s'",
             n ? spec[n - 1] : ' ', of);
}

static AV py_fmt_whole(const PySpec *p, long long v, const char *spec, size_t spec_len) {
    unsigned long long a = v < 0 ? 0ULL - (unsigned long long)v : (unsigned long long)v;
    char digits[80], rev[80], sign[8];
    const char *prefix = "";
    size_t every = 3, n = 0, k, sign_len;
    FB body;
    AV out;
    switch (p->kind) {
    case 'b':
    case 'o':
    case 'x':
    case 'X': {
        unsigned base = p->kind == 'b' ? 2 : p->kind == 'o' ? 8 : 16;
        const char *set = p->kind == 'X' ? "0123456789ABCDEF" : "0123456789abcdef";
        prefix = p->kind == 'b' ? "0b" : p->kind == 'o' ? "0o" : p->kind == 'x' ? "0x" : "0X";
        every = 4;
        do {
            rev[n++] = set[a % base];
            a /= base;
        } while (a);
        for (k = 0; k < n; k++) digits[k] = rev[n - 1 - k];
        break;
    }
    case 'c': {
        SB one = {NULL, 0, 0};
        if (v < 0 || v > 0x10FFFF || (v >= 0xD800 && v <= 0xDFFF))
            ahs_fail("OverflowError: %%c arg not in range(0x110000)");
        sb_put_cp(&one, (uint32_t)v);
        out = py_fmt_pad(p, "", one.p, one.len, '>');
        free(one.p);
        return out;
    }
    case 0:
    case 'd':
    case 'n':
        do {
            rev[n++] = (char)('0' + (int)(a % 10));
            a /= 10;
        } while (a);
        for (k = 0; k < n; k++) digits[k] = rev[n - 1 - k];
        break;
    default:
        py_fmt_unknown(spec, spec_len, "int");
    }
    if (p->has_places) ahs_fail("ValueError: Precision not allowed in integer format specifier");
    sign_len = 0;
    {
        const char *s = py_fmt_sign(p, v < 0);
        while (*s) sign[sign_len++] = *s++;
        if (p->alternate)
            for (s = prefix; *s; s++) sign[sign_len++] = *s;
        sign[sign_len] = '\0';
    }
    if (!p->group) return py_fmt_pad(p, sign, digits, n, '>');
    fb_init(&body);
    py_fmt_grouped(p, digits, n, every, p->width > sign_len ? p->width - sign_len : 0, &body);
    out = py_fmt_pad(p, sign, body.p, body.len, '>');
    fb_free(&body);
    return out;
}

/* The exact decimal of `a` (finite, not negative) with `places` digits after the point, ties
   to even, as `%.*f` writes it. Without `printf` when the digits fit in 52 bits: `a * 10^p`
   is worked out exactly as the sum of two Floats, and that sum's place against the halfway
   point is the sign of one more correctly rounded addition. */
static void py_fmt_fixed(FB *b, double a, size_t places) {
    static const double p10[16] = {1e0, 1e1, 1e2,  1e3,  1e4,  1e5,  1e6,  1e7,
                                   1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15};
    if (places <= 15 && (a == 0.0 || (a >= 1e-250 && a * p10[places] < 4503599627370496.0))) {
        double hi, lo, f, half;
        unsigned long long m;
        char rev[40];
        size_t n = 0, k;
        ahs_two_prod(a, p10[places], &hi, &lo);
        f = floor(hi);
        {
            volatile double t = (hi - f) - 0.5;
            volatile double s = t + lo;
            half = s;
        }
        m = (unsigned long long)f;
        /* Rounding gives 0 only for an exact 0: then the product is halfway. */
        if (half > 0.0 || (half == 0.0 && (m & 1))) m++;
        do {
            rev[n++] = (char)('0' + (int)(m % 10));
            m /= 10;
        } while (m || n <= places);
        for (k = n; k > places; k--) fb_putc(b, rev[k - 1]);
        if (places) {
            fb_putc(b, '.');
            for (k = places; k > 0; k--) fb_putc(b, rev[k - 1]);
        }
        return;
    }
    {
        char *buf = (char *)malloc(places + 400);
        if (!buf) ahs_fail("out of memory");
        snprintf(buf, places + 400, "%.*f", (int)places, a);
        fb_puts(b, buf);
        free(buf);
    }
}

/* `%.*e` with Python's exponent: a sign and at least two digits (as C writes it). */
static void py_fmt_exp(FB *b, double a, size_t places) {
    char buf[400];
    snprintf(buf, sizeof buf, "%.*e", (int)places, a);
    fb_puts(b, buf);
}

static size_t py_trimmed(const char *p, size_t n) {
    if (!memchr(p, '.', n)) return n;
    while (n && p[n - 1] == '0') n--;
    if (n && p[n - 1] == '.') n--;
    return n;
}

/* `places` significant digits; an exponent for the very large and the very small. */
static void py_fmt_general(FB *b, double a, size_t places, int keep_point, int alternate) {
    FB e;
    const char *mark;
    int exp, limit;
    /* Zero goes the same way, with the exponent 0: `{0.0:.1}` is `0e+00`, as in Python. */
    fb_init(&e);
    py_fmt_exp(&e, a, places - 1);
    mark = strchr(e.p, 'e');
    exp = atoi(mark + 1);
    limit = (int)places - keep_point;
    if (limit < !keep_point) limit = !keep_point;
    if (exp < -4 || exp >= limit) {
        fb_put(b, e.p, alternate ? (size_t)(mark - e.p) : py_trimmed(e.p, (size_t)(mark - e.p)));
        fb_puts(b, mark);
    } else {
        int after = (int)places - 1 - exp;
        FB f;
        size_t kept;
        fb_init(&f);
        py_fmt_fixed(&f, a, (size_t)(after < 0 ? 0 : after));
        kept = alternate ? f.len : py_trimmed(f.p, f.len);
        fb_put(b, f.p, kept);
        if (keep_point && !memchr(f.p, '.', kept)) fb_puts(b, ".0");
        fb_free(&f);
    }
    fb_free(&e);
}

static AV py_fmt_number(const PySpec *p, double x, const char *spec, size_t spec_len) {
    const char *sign;
    double a = fabs(x);
    int upper = p->kind == 'E' || p->kind == 'F' || p->kind == 'G';
    size_t places = p->has_places ? p->places : 6, k;
    FB body;
    AV out;
    fb_init(&body);
    if (!isfinite(a)) {
        /* Any kind, as the interpreter has it. */
        fb_puts(&body, isnan(a) ? "nan" : "inf");
    } else {
        switch (p->kind) {
        case 'f':
        case 'F':
            py_fmt_fixed(&body, a, places);
            break;
        case '%':
            py_fmt_fixed(&body, a * 100.0, places);
            break;
        case 'e':
        case 'E':
            py_fmt_exp(&body, a, places);
            break;
        case 'g':
        case 'G':
        case 'n':
            py_fmt_general(&body, a, places ? places : 1, 0, p->alternate);
            break;
        case 0:
            if (p->has_places) {
                py_fmt_general(&body, a, places ? places : 1, 1, p->alternate);
            } else {
                SB t = {NULL, 0, 0};
                sb_put_py_float(&t, a);
                fb_put(&body, t.p, t.len);
                free(t.p);
            }
            break;
        default:
            fb_free(&body);
            py_fmt_unknown(spec, spec_len, "float");
        }
    }
    {
        /* `z`: a number that rounds to zero is written without its minus. */
        int negative = signbit(x) && !isnan(x), nonzero = 0;
        for (k = 0; k < body.len; k++)
            if (body.p[k] >= '1' && body.p[k] <= '9') nonzero = 1;
        if (p->no_neg_zero && !nonzero) negative = 0;
        sign = py_fmt_sign(p, negative);
    }
    /* `#`: the point stays, also with no digits after it. */
    if (p->alternate && isfinite(a) && !memchr(body.p, '.', body.len)) {
        char *e = (char *)memchr(body.p, 'e', body.len);
        size_t at = e ? (size_t)(e - body.p) : body.len;
        fb_putc(&body, ' ');
        memmove(body.p + at + 1, body.p + at, body.len - 1 - at);
        body.p[at] = '.';
    }
    if (p->group && isfinite(a)) {
        size_t at = body.len, percent = p->kind == '%', room, used;
        FB whole;
        for (k = 0; k < body.len; k++) {
            if (body.p[k] == '.' || body.p[k] == 'e') {
                at = k;
                break;
            }
        }
        used = strlen(sign) + (body.len - at) + percent;
        room = p->width > used ? p->width - used : 0;
        fb_init(&whole);
        py_fmt_grouped(p, body.p, at, 3, room, &whole);
        fb_put(&whole, body.p + at, body.len - at);
        fb_free(&body);
        fb_init(&body);
        fb_put(&body, whole.p, whole.len);
        fb_free(&whole);
    }
    if (p->kind == '%') fb_putc(&body, '%');
    if (upper)
        for (k = 0; k < body.len; k++)
            if (body.p[k] >= 'a' && body.p[k] <= 'z') body.p[k] = (char)(body.p[k] - 32);
    out = py_fmt_pad(p, sign, body.p, body.len, '>');
    fb_free(&body);
    return out;
}

/* Dates of Python's library, kept as texts (`2026-03-01`, `2026-03-01 10:30:00`), as
   pyfmt.rs and pysys.rs have them: reading one, writing one, `strftime`, `strptime`, the ISO
   week, and the clock. Every error is found before anything is built. */
typedef struct {
    int64_t year, month, day;
    int has_time, has_offset;
    int64_t time;   /* microseconds since midnight */
    int64_t offset; /* seconds ahead of UTC */
} PyMoment;

static const char *const py_months[12] = {"January", "February", "March",     "April",
                                          "May",     "June",     "July",      "August",
                                          "September", "October", "November", "December"};
static const char *const py_days[7] = {"Monday", "Tuesday",  "Wednesday", "Thursday",
                                       "Friday", "Saturday", "Sunday"};

static int64_t py_div_floor(int64_t a, int64_t b) {
    int64_t q = a / b;
    return (a % b != 0 && ((a < 0) != (b < 0))) ? q - 1 : q;
}

static int64_t py_mod_floor(int64_t a, int64_t b) { return a - py_div_floor(a, b) * b; }

static int64_t py_days_from_civil(int64_t y, int64_t m, int64_t d) {
    int64_t era, yoe, doy;
    if (m <= 2) y -= 1;
    era = py_div_floor(y, 400);
    yoe = py_mod_floor(y, 400);
    doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    return era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468;
}

static void py_civil_from_days(int64_t z, int64_t *y, int64_t *m, int64_t *d) {
    int64_t era, doe, yoe, doy, mp;
    z = z > INT64_MAX - 719468 ? INT64_MAX : z + 719468;
    era = py_div_floor(z, 146097);
    doe = py_mod_floor(z, 146097);
    yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    mp = (5 * doy + 2) / 153;
    *m = mp < 10 ? mp + 3 : mp - 9;
    *y = yoe + era * 400 + (*m <= 2);
    *d = doy - (153 * mp + 2) / 5 + 1;
}

static int64_t py_month_days(int64_t y, int64_t m) {
    if (m == 2) return (y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)) ? 29 : 28;
    if (m == 4 || m == 6 || m == 9 || m == 11) return 30;
    return 31;
}

static void py_check_date(int64_t y, int64_t m, int64_t d) {
    if (y < 1 || y > 9999) ahs_fail("ValueError: year %lld is out of range", (long long)y);
    if (m < 1 || m > 12) ahs_fail("ValueError: month must be in 1..12");
    if (d < 1 || d > py_month_days(y, m)) ahs_fail("ValueError: day is out of range for month");
}

static AHS_NORETURN void py_bad_iso(const AStr *s) {
    ahs_fail("ValueError: Invalid isoformat string: '%.*s'", (int)s->len, s->data);
}

static int py_two(const char *b, size_t n, size_t at, int64_t *out) {
    if (at + 2 > n || b[at] < '0' || b[at] > '9' || b[at + 1] < '0' || b[at + 1] > '9')
        return 0;
    *out = (b[at] - '0') * 10 + (b[at + 1] - '0');
    return 1;
}

/* `Moment::read`: `2026-03-01`, `2026-03-01 10:30`, `..T10:30:00.123456+03:00`, `..Z`. */
static PyMoment py_moment_read(AV v) {
    PyMoment m;
    const char *b;
    size_t n, at;
    int64_t y1 = 0, y2 = 0, h = 0, min = 0, sec = 0, us = 0;
    memset(&m, 0, sizeof m);
    if (v.tag != AT_STR) ahs_fail("TypeError: `datetime` needs a text, found %s", ahs_type_name(v));
    b = v.u.s->data;
    n = v.u.s->len;
    if (n < 10) py_bad_iso(v.u.s);
    if (!py_two(b, n, 0, &y1) || !py_two(b, n, 2, &y2) || !py_two(b, n, 5, &m.month) ||
        !py_two(b, n, 8, &m.day) || b[4] != '-' || b[7] != '-')
        py_bad_iso(v.u.s);
    m.year = y1 * 100 + y2;
    if (n > 10) {
        if (b[10] != ' ' && b[10] != 'T') py_bad_iso(v.u.s);
        if (!py_two(b, n, 11, &h)) py_bad_iso(v.u.s);
        if (n > 13 && !py_two(b, n, 14, &min)) py_bad_iso(v.u.s);
        at = n > 13 ? 16 : 13;
        if (at < n && b[at] == ':') {
            if (!py_two(b, n, at + 1, &sec)) py_bad_iso(v.u.s);
            at += 3;
        }
        if (at < n && b[at] == '.') {
            int64_t unit = 100000;
            at++;
            while (at < n && (b[at] >= '0' && b[at] <= '9')) {
                us += (b[at] - '0') * unit;
                unit /= 10;
                at++;
            }
        }
        if (h > 23 || min > 59 || sec > 59) py_bad_iso(v.u.s);
        m.has_time = 1;
        m.time = ((h * 60 + min) * 60 + sec) * 1000000 + us;
        if (at < n) {
            if (b[at] == 'Z' && at + 1 == n) {
                m.has_offset = 1;
                m.offset = 0;
            } else if (b[at] == '+' || b[at] == '-') {
                int64_t fh, fm = 0;
                if (!py_two(b, n, at + 1, &fh)) py_bad_iso(v.u.s);
                if (at + 3 < n && b[at + 3] == ':') {
                    if (!py_two(b, n, at + 4, &fm)) py_bad_iso(v.u.s);
                } else if (!py_two(b, n, at + 3, &fm)) {
                    fm = 0;
                }
                m.has_offset = 1;
                m.offset = (b[at] == '-' ? -1 : 1) * (fh * 3600 + fm * 60);
            } else {
                py_bad_iso(v.u.s);
            }
        }
    }
    py_check_date(m.year, m.month, m.day);
    return m;
}

static int64_t py_moment_days(const PyMoment *m) { return py_days_from_civil(m->year, m->month, m->day); }

static void py_moment_clock(const PyMoment *m, int64_t *h, int64_t *mi, int64_t *s, int64_t *us) {
    int64_t t = m->has_time ? m->time : 0, secs = t / 1000000;
    *h = secs / 3600;
    *mi = secs / 60 % 60;
    *s = secs % 60;
    *us = t % 1000000;
}

static void fb_printf(FB *b, const char *fmt, ...) {
    char buf[96];
    int k;
    va_list ap;
    va_start(ap, fmt);
    k = vsnprintf(buf, sizeof buf, fmt, ap);
    va_end(ap);
    if (k > 0) fb_put(b, buf, (size_t)k < sizeof buf ? (size_t)k : sizeof buf - 1);
}

static void py_offset_text(FB *b, int64_t far, const char *between) {
    char sign = far < 0 ? '-' : '+';
    if (far < 0) far = -far;
    fb_printf(b, "%c%02lld%s%02lld", sign, (long long)(far / 3600), between,
              (long long)(far / 60 % 60));
}

static void py_moment_text(FB *b, const PyMoment *m) {
    fb_printf(b, "%04lld-%02lld-%02lld", (long long)m->year, (long long)m->month, (long long)m->day);
    if (m->has_time) {
        int64_t h, mi, s, us;
        py_moment_clock(m, &h, &mi, &s, &us);
        fb_printf(b, " %02lld:%02lld:%02lld", (long long)h, (long long)mi, (long long)s);
        if (us > 0) fb_printf(b, ".%06lld", (long long)us);
        if (m->has_offset) py_offset_text(b, m->offset, ":");
    }
}

static void py_iso_week(const PyMoment *m, int64_t *year, int64_t *week, int64_t *weekday) {
    int64_t days = py_moment_days(m), wd = py_mod_floor(days + 3, 7), thursday = days - wd + 3;
    int64_t y, mo, d;
    py_civil_from_days(thursday, &y, &mo, &d);
    *year = y;
    *week = (thursday - py_days_from_civil(y, 1, 1)) / 7 + 1;
    *weekday = wd + 1;
}

static int64_t py_local_offset(int64_t seconds) {
    time_t t = (time_t)seconds;
    struct tm local, utc;
    {
        /* C99 has no localtime_r: each answer is copied out at once. */
        struct tm *p = localtime(&t);
        if (!p) return 0;
        local = *p;
        p = gmtime(&t);
        if (!p) return 0;
        utc = *p;
    }
    {
        int64_t l = py_days_from_civil(local.tm_year + 1900, local.tm_mon + 1, local.tm_mday) * 86400 +
                    local.tm_hour * 3600 + local.tm_min * 60 + local.tm_sec;
        int64_t u = py_days_from_civil(utc.tm_year + 1900, utc.tm_mon + 1, utc.tm_mday) * 86400 +
                    utc.tm_hour * 3600 + utc.tm_min * 60 + utc.tm_sec;
        return l - u;
    }
}

/* A `%` code `strftime` does not know; the whole format is looked at before anything is
   written, so the error leaves nothing behind. */
static void py_strftime_check(const char *f, size_t n) {
    size_t i = 0;
    while (i < n) {
        size_t len;
        if (f[i] != '%') {
            i++;
            continue;
        }
        i++;
        if (i >= n) return;
        if (f[i] == '-') {
            i++;
            if (i >= n) {
                ahs_fail("ValueError: the date format `%%-` is not there");
            }
        }
        len = (size_t)utf8_len((unsigned char)f[i]);
        if (len == 1 && f[i] && strchr("dmyHIMSYGVUWjfpBbhAawuzZFTXDxRcsnt%", f[i])) {
            i++;
            continue;
        }
        {
            char shown[8];
            if (i + len > n) len = n - i;
            memcpy(shown, f + i, len);
            shown[len] = '\0';
            ahs_fail("ValueError: the date format `%%%s` is not there", shown);
        }
    }
}

static void py_strftime_into(FB *out, const PyMoment *m, const char *f, size_t n) {
    int64_t hour, minute, second, us, days = py_moment_days(m), weekday, of_year, twelve;
    size_t i = 0;
    py_moment_clock(m, &hour, &minute, &second, &us);
    weekday = py_mod_floor(days + 3, 7);
    of_year = days - py_days_from_civil(m->year, 1, 1) + 1;
    twelve = hour % 12 == 0 ? 12 : hour % 12;
    while (i < n) {
        char code;
        int bare = 0;
        if (f[i] != '%') {
            size_t start = i;
            while (i < n && f[i] != '%') i++;
            fb_put(out, f + start, i - start);
            continue;
        }
        i++;
        if (i >= n) {
            fb_putc(out, '%');
            break;
        }
        if (f[i] == '-') {
            bare = 1;
            i++;
        }
        code = f[i++];
#define PY_TWO(x) fb_printf(out, bare ? "%lld" : "%02lld", (long long)(x))
        switch (code) {
        case 'd': PY_TWO(m->day); break;
        case 'm': PY_TWO(m->month); break;
        case 'y': PY_TWO(m->year % 100); break;
        case 'H': PY_TWO(hour); break;
        case 'I': PY_TWO(twelve); break;
        case 'M': PY_TWO(minute); break;
        case 'S': PY_TWO(second); break;
        case 'Y': fb_printf(out, "%lld", (long long)m->year); break;
        case 'G':
        case 'V': {
            int64_t y, w, d;
            py_iso_week(m, &y, &w, &d);
            if (code == 'G')
                fb_printf(out, "%lld", (long long)y);
            else
                PY_TWO(w);
            break;
        }
        case 'U': PY_TWO((of_year + 6 - (weekday + 1) % 7) / 7); break;
        case 'W': PY_TWO((of_year + 6 - weekday) / 7); break;
        case 'j': fb_printf(out, bare ? "%lld" : "%03lld", (long long)of_year); break;
        case 'f': fb_printf(out, "%06lld", (long long)us); break;
        case 'p': fb_puts(out, hour < 12 ? "AM" : "PM"); break;
        case 'B': fb_puts(out, py_months[m->month - 1]); break;
        case 'b':
        case 'h': fb_put(out, py_months[m->month - 1], 3); break;
        case 'A': fb_puts(out, py_days[weekday]); break;
        case 'a': fb_put(out, py_days[weekday], 3); break;
        case 'w': fb_printf(out, "%lld", (long long)((weekday + 1) % 7)); break;
        case 'u': fb_printf(out, "%lld", (long long)(weekday + 1)); break;
        case 'z':
            if (m->has_offset) py_offset_text(out, m->offset, "");
            break;
        case 'Z':
            if (m->has_offset) {
                fb_puts(out, "UTC");
                if (m->offset != 0) py_offset_text(out, m->offset, ":");
            }
            break;
        case 'F': py_strftime_into(out, m, "%Y-%m-%d", 8); break;
        case 'T':
        case 'X': py_strftime_into(out, m, "%H:%M:%S", 8); break;
        case 'D':
        case 'x': py_strftime_into(out, m, "%m/%d/%y", 8); break;
        case 'R': py_strftime_into(out, m, "%H:%M", 5); break;
        case 'c':
            py_strftime_into(out, m, "%a %b ", 6);
            fb_printf(out, "%2lld ", (long long)m->day);
            py_strftime_into(out, m, "%H:%M:%S %Y", 11);
            break;
        case 's': {
            int64_t seconds = days * 86400 + (m->has_time ? m->time : 0) / 1000000;
            int64_t far = m->has_offset ? m->offset : py_local_offset(seconds);
            fb_printf(out, "%lld", (long long)(seconds - far));
            break;
        }
        case 'n': fb_putc(out, '\n'); break;
        case 't': fb_putc(out, '\t'); break;
        default: fb_putc(out, '%'); break;
        }
#undef PY_TWO
    }
}

AHS_FN AV ahs_py_strftime(AV when, AV format) {
    PyMoment m;
    FB out;
    if (format.tag != AT_STR)
        ahs_fail("TypeError: `strftime` needs a text, found %s", ahs_type_name(format));
    m = py_moment_read(when);
    py_strftime_check(format.u.s->data, format.u.s->len);
    fb_init(&out);
    py_strftime_into(&out, &m, format.u.s->data, format.u.s->len);
    return fb_finish(&out);
}

/* The length of the character Rust's `char::is_whitespace` calls white at `p`, else 0. */
static size_t py_white(const char *p, size_t left) {
    const unsigned char *u = (const unsigned char *)p;
    uint32_t cp;
    size_t len;
    if (!left) return 0;
    if (u[0] < 0x80) return (u[0] == ' ' || (u[0] >= 9 && u[0] <= 13)) ? 1 : 0;
    len = (size_t)utf8_len(u[0]);
    if (len > left || len < 2) return 0;
    cp = len == 2 ? ((uint32_t)(u[0] & 0x1F) << 6) | (u[1] & 0x3F)
       : len == 3 ? ((uint32_t)(u[0] & 0x0F) << 12) | ((uint32_t)(u[1] & 0x3F) << 6) | (u[2] & 0x3F)
                  : 0;
    if (cp == 0x85 || cp == 0xA0 || cp == 0x1680 || (cp >= 0x2000 && cp <= 0x200A) ||
        cp == 0x2028 || cp == 0x2029 || cp == 0x202F || cp == 0x205F || cp == 0x3000)
        return len;
    return 0;
}

static int py_word(const char *s, size_t n, size_t *i, const char *const *words, size_t count,
                   int short_form, int64_t *out) {
    size_t k;
    for (k = 0; k < count; k++) {
        size_t len = short_form ? 3 : strlen(words[k]), j;
        if (*i + len > n) continue;
        for (j = 0; j < len; j++) {
            char a = s[*i + j], w = words[k][j];
            if (a >= 'A' && a <= 'Z') a = (char)(a + 32);
            if (w >= 'A' && w <= 'Z') w = (char)(w + 32);
            if (a != w) break;
        }
        if (j == len) {
            *i += len;
            *out = (int64_t)k + 1;
            return 1;
        }
    }
    return 0;
}

static int py_digits(const char *s, size_t n, size_t *i, size_t most, int64_t *out) {
    size_t start = *i;
    int64_t v = 0;
    while (*i < n && *i - start < most && s[*i] >= '0' && s[*i] <= '9') {
        v = v * 10 + (s[*i] - '0');
        (*i)++;
    }
    *out = v;
    return *i > start;
}

/* `datetime.strptime(text, format)` as the text the library keeps. */
AHS_FN AV ahs_py_strptime(AV text, AV format) {
    const char *s, *f;
    size_t n, fn, i = 0, k = 0;
    PyMoment m;
    int64_t hour = 0, minute = 0, second = 0, us = 0, of_year = -1, v;
    int twelve = -1;
    char whole[512];
    size_t wn = 0;
    FB out;
    if (text.tag != AT_STR) ahs_fail("TypeError: `strptime` needs a text, found %s", ahs_type_name(text));
    if (format.tag != AT_STR) ahs_fail("TypeError: `strptime` needs a text, found %s", ahs_type_name(format));
    s = text.u.s->data;
    n = text.u.s->len;
    /* The formats that stand for several. */
    for (k = 0; k < format.u.s->len && wn + 12 < sizeof whole; k++) {
        const char *src = format.u.s->data;
        if (src[k] == '%' && k + 1 < format.u.s->len) {
            const char *rep = src[k + 1] == 'T' ? "%H:%M:%S" : src[k + 1] == 'F' ? "%Y-%m-%d"
                            : src[k + 1] == 'R' ? "%H:%M" : src[k + 1] == 'D' ? "%m/%d/%y" : NULL;
            if (rep) {
                size_t r = strlen(rep);
                memcpy(whole + wn, rep, r);
                wn += r;
                k++;
                continue;
            }
            whole[wn++] = src[k++];
        }
        whole[wn++] = src[k];
    }
    if (k < format.u.s->len) ahs_fail("ValueError: the date format is too long");
    f = whole;
    fn = wn;
    memset(&m, 0, sizeof m);
    m.year = 1900;
    m.month = 1;
    m.day = 1;
#define PY_BAD() goto bad
    for (k = 0; k < fn;) {
        size_t wl = py_white(f + k, fn - k);
        char code;
        if (wl) {
            size_t sl;
            k += wl;
            while ((sl = py_white(s + i, n - i)) != 0) i += sl;
            continue;
        }
        if (f[k] != '%') {
            size_t len = (size_t)utf8_len((unsigned char)f[k]);
            if (k + len > fn) len = fn - k;
            if (i + len > n || memcmp(s + i, f + k, len) != 0) PY_BAD();
            i += len;
            k += len;
            continue;
        }
        k++;
        if (k >= fn) PY_BAD();
        code = f[k++];
        switch (code) {
        case 'Y': {
            size_t start = i;
            if (!py_digits(s, n, &i, 4, &m.year) || i - start != 4) PY_BAD();
            break;
        }
        case 'y':
            if (!py_digits(s, n, &i, 2, &v)) PY_BAD();
            m.year = v < 69 ? 2000 + v : 1900 + v;
            break;
        case 'm':
            if (!py_digits(s, n, &i, 2, &v) || v < 1 || v > 12) PY_BAD();
            m.month = v;
            break;
        case 'd':
            if (!py_digits(s, n, &i, 2, &v) || v < 1 || v > 31) PY_BAD();
            m.day = v;
            break;
        case 'H':
            if (!py_digits(s, n, &i, 2, &v) || v > 23) PY_BAD();
            hour = v;
            break;
        case 'I':
            if (!py_digits(s, n, &i, 2, &v) || v < 1 || v > 12) PY_BAD();
            hour = v;
            if (twelve < 0) twelve = 0;
            break;
        case 'M':
            if (!py_digits(s, n, &i, 2, &v) || v > 59) PY_BAD();
            minute = v;
            break;
        case 'S':
            if (!py_digits(s, n, &i, 2, &v) || v > 59) PY_BAD();
            second = v;
            break;
        case 'j':
            if (!py_digits(s, n, &i, 3, &v) || v < 1 || v > 366) PY_BAD();
            of_year = v;
            break;
        case 'f': {
            size_t start = i, d;
            if (!py_digits(s, n, &i, 6, &v)) PY_BAD();
            for (d = i - start; d < 6; d++) v *= 10;
            us = v;
            break;
        }
        case 'p': {
            static const char *const ampm[2] = {"am", "pm"};
            if (!py_word(s, n, &i, ampm, 2, 0, &v)) PY_BAD();
            twelve = v == 2;
            break;
        }
        case 'B':
            if (!py_word(s, n, &i, py_months, 12, 0, &m.month)) PY_BAD();
            break;
        case 'b':
        case 'h':
            if (!py_word(s, n, &i, py_months, 12, 1, &m.month)) PY_BAD();
            break;
        case 'A':
            if (!py_word(s, n, &i, py_days, 7, 0, &v)) PY_BAD();
            break;
        case 'a':
            if (!py_word(s, n, &i, py_days, 7, 1, &v)) PY_BAD();
            break;
        case 'z':
            if (i < n && s[i] == 'Z') {
                i++;
                m.has_offset = 1;
                m.offset = 0;
            } else {
                int64_t sign, h, mi;
                if (i >= n || (s[i] != '+' && s[i] != '-')) PY_BAD();
                sign = s[i] == '-' ? -1 : 1;
                i++;
                if (!py_digits(s, n, &i, 2, &h)) PY_BAD();
                if (i < n && s[i] == ':') i++;
                if (!py_digits(s, n, &i, 2, &mi)) PY_BAD();
                m.has_offset = 1;
                m.offset = sign * (h * 3600 + mi * 60);
            }
            break;
        case '%':
            if (i >= n || s[i] != '%') PY_BAD();
            i++;
            break;
        default: {
            char shown[8];
            size_t len = (size_t)utf8_len((unsigned char)code);
            if (k - 1 + len > fn) len = fn - (k - 1);
            memcpy(shown, f + k - 1, len);
            shown[len] = '\0';
            ahs_fail("ValueError: the date format `%%%s` is not there", shown);
        }
        }
    }
#undef PY_BAD
    if (i != n) ahs_fail("ValueError: unconverted data remains: %.*s", (int)(n - i), s + i);
    if (twelve >= 0) hour = hour % 12 + (twelve ? 12 : 0);
    m.has_time = 1;
    m.time = ((hour * 60 + minute) * 60 + second) * 1000000 + us;
    if (of_year >= 0) {
        int64_t days = py_days_from_civil(m.year, 1, 1) + of_year - 1;
        py_civil_from_days(days, &m.year, &m.month, &m.day);
        if (m.year < 1 || m.year > 9999) ahs_fail("OverflowError: date value out of range");
    }
    py_check_date(m.year, m.month, m.day);
    fb_init(&out);
    py_moment_text(&out, &m);
    return fb_finish(&out);
bad:
    ahs_fail("ValueError: time data '%.*s' does not match format '%.*s'", (int)n, s,
             (int)format.u.s->len, format.u.s->data);
    return ahs_unit();
}

/* `[days since 1970, microseconds of the day, seconds ahead of UTC, year, month, day]`. */
static AV ahs_py_moment(AV when) {
    PyMoment m = py_moment_read(when);
    AV out = ahs_list_new(6);
    ahs_list_push_move(out, ahs_int(py_moment_days(&m)));
    ahs_list_push_move(out, m.has_time ? ahs_int(m.time) : ahs_unit());
    ahs_list_push_move(out, m.has_offset ? ahs_int(m.offset) : ahs_unit());
    ahs_list_push_move(out, ahs_int(m.year));
    ahs_list_push_move(out, ahs_int(m.month));
    ahs_list_push_move(out, ahs_int(m.day));
    return out;
}

static AV ahs_py_moment_text(AV days, AV time, AV offset) {
    PyMoment m;
    FB out;
    if (days.tag != AT_INT && days.tag != AT_BOOL)
        ahs_fail("TypeError: `date` needs a whole number, found %s", ahs_type_name(days));
    memset(&m, 0, sizeof m);
    py_civil_from_days(days.tag == AT_INT ? days.u.i : days.u.b, &m.year, &m.month, &m.day);
    if (m.year < 1 || m.year > 9999) ahs_fail("OverflowError: date value out of range");
    if (time.tag == AT_INT) {
        m.has_time = 1;
        m.time = time.u.i;
    }
    if (offset.tag == AT_INT) {
        m.has_offset = 1;
        m.offset = offset.u.i;
    }
    fb_init(&out);
    py_moment_text(&out, &m);
    return fb_finish(&out);
}

static int64_t py_date_int(AV v) {
    if (v.tag == AT_INT) return v.u.i;
    if (v.tag == AT_BOOL) return v.u.b;
    ahs_fail("TypeError: `date` needs a whole number, found %s", ahs_type_name(v));
    return 0;
}

static const char *ahs_kind_name(AV v);

/* Every error `format` can give for `v` and the spec, before anything is built (a `try`
   takes the error, so nothing may be held then), in Python's order (`format` in pyfmt.rs).
   `owned` is freed first. */
static void py_fmt_check(AV v, const PySpec *p, const char *s, size_t n, FB *owned) {
    const char *of = ahs_kind_name(v), *why = NULL;
    int whole = v.tag == AT_INT || (v.tag == AT_BOOL && n > 0);
    char kind = p->kind ? p->kind : whole ? 'd' : v.tag == AT_FLOAT ? 0 : 's';
    int plain = v.tag == AT_UNIT || v.tag == AT_LIST ||
                (v.tag == AT_MAP && (v.u.m->kind == AK_SET || v.u.m->kind == AK_FROZEN));
    if (plain && n > 0) {
        if (owned) fb_free(owned);
        ahs_fail("TypeError: unsupported format string passed to %s.__format__", of);
    }
    if (p->both_groups) {
        if (owned) fb_free(owned);
        ahs_fail("ValueError: Cannot specify both ',' and '_'.");
    }
    if (p->group) {
        int fits = (kind && strchr("defgEG%F", kind)) || !kind ||
                   (p->group == '_' && strchr("boxX", kind));
        if (!fits) {
            if (owned) fb_free(owned);
            ahs_fail("ValueError: Cannot specify '%c' with '%c'.", p->group, kind);
        }
    }
    if (whole && p->kind && strchr("eEfFgG%", p->kind)) return;
    if (whole) {
        long long w = v.tag == AT_BOOL ? v.u.b : v.u.i;
        if (!strchr("bcdoxXn", kind)) {
            if (owned) fb_free(owned);
            py_fmt_unknown(s, n, of);
        }
        if (p->has_places)
            why = "ValueError: Precision not allowed in integer format specifier";
        else if (p->no_neg_zero)
            why = "ValueError: Negative zero coercion (z) not allowed in integer format specifier";
        else if (kind == 'c' && p->sign_given)
            why = "ValueError: Sign not allowed with integer format specifier 'c'";
        else if (kind == 'c' && p->alternate)
            why = "ValueError: Alternate form (#) not allowed with integer format specifier 'c'";
        else if (kind == 'c' && (w < 0 || w > 0x10FFFF || (w >= 0xD800 && w <= 0xDFFF)))
            why = "OverflowError: %c arg not in range(0x110000)";
    } else if (v.tag == AT_FLOAT) {
        if (isfinite(v.u.f) && p->kind && !strchr("fF%eEgGn", p->kind)) {
            if (owned) fb_free(owned);
            py_fmt_unknown(s, n, of);
        }
    } else {
        if (kind != 's') {
            if (owned) fb_free(owned);
            py_fmt_unknown(s, n, of);
        }
        if (p->sign_given && p->sign == ' ')
            why = "ValueError: Space not allowed in string format specifier";
        else if (p->sign_given)
            why = "ValueError: Sign not allowed in string format specifier";
        else if (p->no_neg_zero)
            why = "ValueError: Negative zero coercion (z) not allowed in string format specifier";
        else if (p->alternate)
            why = "ValueError: Alternate form (#) not allowed in string format specifier";
        else if (p->align == '=')
            why = "ValueError: '=' alignment not allowed in string format specifier";
    }
    if (why) {
        if (owned) fb_free(owned);
        ahs_fail("%s", why);
    }
}

static void py_fmt_invalid(AV v, const char *s, size_t n, FB *owned) {
    char shown[128];
    size_t k = n < sizeof shown - 1 ? n : sizeof shown - 1;
    memcpy(shown, s, k);
    shown[k] = '\0';
    if (owned) fb_free(owned);
    ahs_fail("ValueError: Invalid format specifier '%s%s' for object of type '%s'", shown,
             k < n ? "..." : "", ahs_kind_name(v));
}

/* `v` in the spec, once `py_fmt_check` has found nothing wrong. */
static AV py_fmt_build(AV v, const PySpec *p, const char *s, size_t n) {
    if (v.tag == AT_BOOL && n > 0 && p->kind && strchr("eEfFgG%", p->kind))
        return py_fmt_number(p, (double)v.u.b, s, n);
    if (v.tag == AT_BOOL && n > 0) return py_fmt_whole(p, v.u.b, s, n);
    if (v.tag == AT_INT && p->kind && strchr("eEfFgG%", p->kind))
        return py_fmt_number(p, (double)v.u.i, s, n);
    if (v.tag == AT_INT) return py_fmt_whole(p, v.u.i, s, n);
    if (v.tag == AT_FLOAT) return py_fmt_number(p, v.u.f, s, n);
    {
        SB shown = {NULL, 0, 0};
        AV out;
        size_t len;
        sb_put_py(&shown, v, 0);
        len = shown.len;
        if (p->has_places) {
            size_t chars = 0, k = 0;
            while (k < shown.len && chars < p->places) {
                k += (size_t)utf8_len((unsigned char)shown.p[k]);
                chars++;
            }
            len = k < shown.len ? k : shown.len;
        }
        out = py_fmt_pad(p, "", shown.p ? shown.p : "", len, '<');
        free(shown.p);
        return out;
    }
}

AHS_FN AV ahs_py_fmt(AV v, AV spec) {
    PySpec p;
    const char *s;
    size_t n;
    if (spec.tag != AT_STR)
        ahs_fail("TypeError: `format` needs a text, found %s", ahs_type_name(spec));
    s = spec.u.s->data;
    n = spec.u.s->len;
    /* A date kept as a text, in a date format. */
    if (v.tag == AT_STR && memchr(s, '%', n) && !py_spec_read(s, n, &p))
        return ahs_py_strftime(v, spec);
    if (!py_spec_read(s, n, &p)) py_fmt_invalid(v, s, n, NULL);
    py_fmt_check(v, &p, s, n, NULL);
    return py_fmt_build(v, &p, s, n);
}

/* `"%s has %.2f" % (name, x)` (pyfmt.rs `percent`): Python's `%` formatting, every flag
   (`-0+ #`), widths and places (also `*`), `%(name)s` of a dict, and the kinds
   `d i u o x X e E f F g G c s r a`, with Python's errors. */
typedef struct {
    int left, zero, plus, space, alt;
    size_t width;
    int has_prec;
    size_t prec;
} PyPct;

static size_t py_utf8_count(const char *p, size_t n) {
    size_t i, k = 0;
    for (i = 0; i < n; i++)
        if (((unsigned char)p[i] & 0xC0) != 0x80) k++;
    return k;
}

static void py_pct_spaces(FB *out, size_t k, char c) {
    while (k--) fb_putc(out, c);
}

/* `text` in `width` characters, with spaces before it, or after it under `-`. */
static void py_pct_pad(FB *out, const char *p, size_t n, size_t width, int left) {
    size_t have = py_utf8_count(p, n), room = width > have ? width - have : 0;
    if (!left) py_pct_spaces(out, room, ' ');
    fb_put(out, p, n);
    if (left) py_pct_spaces(out, room, ' ');
}

/* A whole number: places as least digits, the sign, the prefix of `#`, then the width with
   spaces, or with zeros after the sign under `0` (`put_number` in pyfmt.rs). */
static void py_pct_number(FB *out, const PyPct *f, int neg, const char *prefix, const char *digits) {
    const char *sign = neg ? "-" : f->plus ? "+" : f->space ? " " : "";
    size_t dn = strlen(digits), zeros = f->has_prec && f->prec > dn ? f->prec - dn : 0;
    size_t len = strlen(sign) + strlen(prefix) + zeros + dn;
    size_t room = f->width > len ? f->width - len : 0;
    if (room && !f->left && !f->zero) py_pct_spaces(out, room, ' ');
    fb_puts(out, sign);
    fb_puts(out, prefix);
    if (room && !f->left && f->zero) py_pct_spaces(out, room, '0');
    py_pct_spaces(out, zeros, '0');
    fb_puts(out, digits);
    if (room && f->left) py_pct_spaces(out, room, ' ');
}

#define PY_PCT_FAIL(...) \
    do { \
        fb_free(&out); \
        ahs_fail(__VA_ARGS__); \
    } while (0)

AHS_FN AV ahs_py_percent(AV text, AV args) {
    const char *s;
    size_t n, i = 0, next = 0, count;
    AV *items, one = args;
    int mapping = 0, used_key = 0;
    FB out;
    if (text.tag != AT_STR) ahs_fail("TypeError: `%%` needs a text, found %s", ahs_type_name(text));
    s = text.u.s->data;
    n = text.u.s->len;
    if (args.tag == AT_LIST && (args.u.l->tuple || !ahs_py_order)) {
        items = args.u.l->items;
        count = args.u.l->len;
    } else {
        items = &one;
        count = 1;
        mapping = args.tag == AT_LIST || args.tag == AT_MAP;
    }
    fb_init(&out);
    while (i < n) {
        size_t start = i, kind_at, kind_len;
        PyPct f = {0, 0, 0, 0, 0, 0, 0, 0};
        AV v, keyed;
        int has_key = 0;
        unsigned char kind;
        while (i < n && s[i] != '%') i++;
        fb_put(&out, s + start, i - start);
        if (i >= n) break;
        i++;
        if (i < n && s[i] == '%') {
            fb_putc(&out, '%');
            i++;
            continue;
        }
        if (i < n && s[i] == '(') {
            int depth = 1;
            size_t k0, pos;
            if (!mapping) PY_PCT_FAIL("TypeError: format requires a mapping");
            k0 = ++i;
            while (i < n && depth > 0) {
                if (s[i] == '(') depth++;
                else if (s[i] == ')') depth--;
                i++;
            }
            if (depth > 0) PY_PCT_FAIL("ValueError: incomplete format key");
            used_key = 1;
            if (args.tag == AT_MAP) {
                AV key = ahs_str_new(s + k0, i - 1 - k0);
                int found = ahs_map_find(args.u.m, key.u.s, &pos);
                ahs_release(key);
                if (!found) PY_PCT_FAIL("KeyError: %.*s", (int)(i - 1 - k0), s + k0);
                keyed = args.u.m->vals[pos];
            } else {
                PY_PCT_FAIL("TypeError: list indices must be integers or slices, not str");
            }
            has_key = 1;
        }
        for (; i < n; i++) {
            if (s[i] == '-') f.left = 1;
            else if (s[i] == '0') f.zero = 1;
            else if (s[i] == '+') f.plus = 1;
            else if (s[i] == ' ') f.space = 1;
            else if (s[i] == '#') f.alt = 1;
            else break;
        }
        if (i < n && s[i] == '*') {
            AV w;
            i++;
            if (next >= count) PY_PCT_FAIL("TypeError: not enough arguments for format string");
            w = items[next++];
            if (w.tag == AT_INT) {
                if (w.u.i < 0) f.left = 1;
                f.width = w.u.i < 0 ? (size_t)(-(w.u.i + 1)) + 1 : (size_t)w.u.i;
            } else if (w.tag == AT_BOOL) {
                f.width = w.u.b ? 1 : 0;
            } else {
                PY_PCT_FAIL("TypeError: * wants int");
            }
        } else {
            while (i < n && s[i] >= '0' && s[i] <= '9') {
                size_t d = (size_t)(s[i] - '0');
                f.width = f.width > (SIZE_MAX - d) / 10 ? SIZE_MAX : f.width * 10 + d;
                i++;
            }
        }
        if (i < n && s[i] == '.') {
            i++;
            f.has_prec = 1;
            if (i < n && s[i] == '*') {
                AV w;
                i++;
                if (next >= count) PY_PCT_FAIL("TypeError: not enough arguments for format string");
                w = items[next++];
                if (w.tag == AT_INT) f.prec = w.u.i > 0 ? (size_t)w.u.i : 0;
                else if (w.tag == AT_BOOL) f.prec = w.u.b ? 1 : 0;
                else PY_PCT_FAIL("TypeError: * wants int");
            } else {
                while (i < n && s[i] >= '0' && s[i] <= '9') {
                    size_t d = (size_t)(s[i] - '0');
                    f.prec = f.prec > (SIZE_MAX - d) / 10 ? SIZE_MAX : f.prec * 10 + d;
                    i++;
                }
            }
        }
        /* one length mark of C's (`%ld`), which says nothing here */
        if (i < n && (s[i] == 'h' || s[i] == 'l' || s[i] == 'L')) i++;
        if (i >= n) PY_PCT_FAIL("ValueError: incomplete format");
        kind_at = i;
        kind = (unsigned char)s[i];
        kind_len = (size_t)utf8_len(kind);
        if (kind_at + kind_len > n) kind_len = n - kind_at;
        i += kind_len;
        if (has_key) {
            v = keyed;
        } else {
            if (next >= count) PY_PCT_FAIL("TypeError: not enough arguments for format string");
            v = items[next++];
        }
        {
            switch (kind) {
            case 'd':
            case 'i':
            case 'u': {
                char digits[400];
                int neg;
                if (v.tag == AT_INT) {
                    uint64_t m = v.u.i < 0 ? (uint64_t)0 - (uint64_t)v.u.i : (uint64_t)v.u.i;
                    char rev[24];
                    size_t k = 0, j;
                    neg = v.u.i < 0;
                    do {
                        rev[k++] = (char)('0' + m % 10);
                        m /= 10;
                    } while (m);
                    for (j = 0; j < k; j++) digits[j] = rev[k - 1 - j];
                    digits[k] = '\0';
                } else if (v.tag == AT_BOOL) {
                    neg = 0;
                    snprintf(digits, sizeof digits, "%d", v.u.b ? 1 : 0);
                } else if (v.tag == AT_FLOAT) {
                    double t;
                    if (isnan(v.u.f)) PY_PCT_FAIL("ValueError: cannot convert float NaN to integer");
                    if (isinf(v.u.f))
                        PY_PCT_FAIL("OverflowError: cannot convert float infinity to integer");
                    t = trunc(v.u.f);
                    neg = t < 0.0;
                    snprintf(digits, sizeof digits, "%.0f", fabs(t));
                } else {
                    PY_PCT_FAIL("TypeError: %%%c format: a real number is required, not %s", kind,
                                ahs_kind_name(v));
                }
                py_pct_number(&out, &f, neg, "", digits);
                break;
            }
            case 'x':
            case 'X':
            case 'o': {
                char digits[32];
                int64_t nv;
                uint64_t m;
                if (v.tag == AT_INT) nv = v.u.i;
                else if (v.tag == AT_BOOL) nv = v.u.b ? 1 : 0;
                else
                    PY_PCT_FAIL("TypeError: %%%c format: an integer is required, not %s", kind,
                                ahs_kind_name(v));
                m = nv < 0 ? (uint64_t)0 - (uint64_t)nv : (uint64_t)nv;
                snprintf(digits, sizeof digits, kind == 'x' ? "%llx" : kind == 'X' ? "%llX" : "%llo",
                         (unsigned long long)m);
                py_pct_number(&out, &f, nv < 0,
                              !f.alt ? "" : kind == 'x' ? "0x" : kind == 'X' ? "0X" : "0o", digits);
                break;
            }
            case 'e':
            case 'E':
            case 'f':
            case 'F':
            case 'g':
            case 'G': {
                double x;
                PySpec p;
                AV shown;
                if (v.tag == AT_FLOAT) x = v.u.f;
                else if (v.tag == AT_INT) x = (double)v.u.i;
                else if (v.tag == AT_BOOL) x = v.u.b ? 1.0 : 0.0;
                else PY_PCT_FAIL("TypeError: must be real number, not %s", ahs_kind_name(v));
                /* the spec of Python's format language this format stands for, made in place */
                memset(&p, 0, sizeof p);
                p.fill = f.zero && !f.left ? "0" : " ";
                p.fill_len = 1;
                p.align = f.left ? '<' : f.zero ? '=' : 0;
                p.sign = f.plus ? '+' : f.space ? ' ' : '-';
                p.alternate = f.alt;
                p.width = f.width;
                p.has_places = f.has_prec;
                p.places = f.prec;
                p.kind = (char)kind;
                shown = py_fmt_number(&p, x, "", 0);
                fb_put(&out, shown.u.s->data, shown.u.s->len);
                ahs_release(shown);
                break;
            }
            case 's':
                /* a text as it is, in no width: straight into the result */
                if (v.tag == AT_STR && !f.has_prec && f.width == 0) {
                    fb_put(&out, v.u.s->data, v.u.s->len);
                    break;
                }
                /* fall through */
            case 'r':
            case 'a': {
                SB t = {NULL, 0, 0};
                const char *tp;
                size_t tn;
                sb_put_py(&t, v, kind != 's');
                if (kind == 'a') {
                    SB e = {NULL, 0, 0};
                    size_t k = 0;
                    while (k < t.len) {
                        unsigned char c = (unsigned char)t.p[k];
                        int len = utf8_len(c);
                        uint32_t cp;
                        char esc[16];
                        if (c < 0x80) {
                            sb_putc(&e, (char)c);
                            k++;
                            continue;
                        }
                        cp = len == 2 ? (uint32_t)(c & 0x1F) : len == 3 ? (uint32_t)(c & 0x0F) : (uint32_t)(c & 0x07);
                        {
                            int j;
                            for (j = 1; j < len && k + (size_t)j < t.len; j++)
                                cp = (cp << 6) | ((unsigned char)t.p[k + (size_t)j] & 0x3F);
                        }
                        k += (size_t)len;
                        if (cp <= 0xFF) snprintf(esc, sizeof esc, "\\x%02x", cp);
                        else if (cp <= 0xFFFF) snprintf(esc, sizeof esc, "\\u%04x", cp);
                        else snprintf(esc, sizeof esc, "\\U%08x", cp);
                        sb_puts(&e, esc);
                    }
                    free(t.p);
                    t = e;
                }
                tp = t.p ? t.p : "";
                tn = t.len;
                if (f.has_prec) {
                    size_t k = 0, chars = 0;
                    while (k < tn && chars < f.prec) {
                        k += (size_t)utf8_len((unsigned char)tp[k]);
                        chars++;
                    }
                    if (k < tn) tn = k;
                }
                py_pct_pad(&out, tp, tn, f.width, f.left);
                free(t.p);
                break;
            }
            case 'c': {
                char buf[4];
                size_t bl;
                uint32_t cp;
                if (v.tag == AT_INT) {
                    if (v.u.i < 0 || v.u.i >= 0x110000)
                        PY_PCT_FAIL("OverflowError: %%c arg not in range(0x110000)");
                    if (v.u.i >= 0xD800 && v.u.i <= 0xDFFF) PY_PCT_FAIL("ValueError: %%c arg is a surrogate");
                    cp = (uint32_t)v.u.i;
                } else if (v.tag == AT_BOOL) {
                    cp = v.u.b ? 1 : 0;
                } else if (v.tag == AT_STR && v.u.s->len > 0 &&
                           py_utf8_count(v.u.s->data, v.u.s->len) == 1) {
                    py_pct_pad(&out, v.u.s->data, v.u.s->len, f.width, f.left);
                    break;
                } else {
                    PY_PCT_FAIL("TypeError: %%c requires int or char");
                }
                if (cp < 0x80) {
                    buf[0] = (char)cp;
                    bl = 1;
                } else if (cp < 0x800) {
                    buf[0] = (char)(0xC0 | (cp >> 6));
                    buf[1] = (char)(0x80 | (cp & 0x3F));
                    bl = 2;
                } else if (cp < 0x10000) {
                    buf[0] = (char)(0xE0 | (cp >> 12));
                    buf[1] = (char)(0x80 | ((cp >> 6) & 0x3F));
                    buf[2] = (char)(0x80 | (cp & 0x3F));
                    bl = 3;
                } else {
                    buf[0] = (char)(0xF0 | (cp >> 18));
                    buf[1] = (char)(0x80 | ((cp >> 12) & 0x3F));
                    buf[2] = (char)(0x80 | ((cp >> 6) & 0x3F));
                    buf[3] = (char)(0x80 | (cp & 0x3F));
                    bl = 4;
                }
                py_pct_pad(&out, buf, bl, f.width, f.left);
                break;
            }
            default: {
                char shown[8];
                size_t k = kind_len ? kind_len : 1, at = py_utf8_count(s, kind_at);
                uint32_t cp = kind;
                int j;
                if (kind_len) memcpy(shown, s + kind_at, kind_len);
                else shown[0] = ' ';
                shown[k] = '\0';
                if (kind_len > 1) {
                    cp = kind_len == 2 ? (uint32_t)(kind & 0x1F) : kind_len == 3 ? (uint32_t)(kind & 0x0F) : (uint32_t)(kind & 0x07);
                    for (j = 1; (size_t)j < kind_len; j++) cp = (cp << 6) | ((unsigned char)s[kind_at + (size_t)j] & 0x3F);
                }
                PY_PCT_FAIL("ValueError: unsupported format character '%s' (0x%x) at index %zu", shown, cp, at);
            }
            }
        }
    }
    if (!mapping && !used_key && next < count) {
        fb_free(&out);
        ahs_fail("TypeError: not all arguments converted during string formatting");
    }
    return fb_finish(&out);
}

/* Bytes as text the way Rust's `String::from_utf8_lossy` reads them: each longest start of
   a sequence that cannot become a character is one U+FFFD. */
static void sb_put_lossy_utf8(SB *b, const char *p, size_t n) {
    const unsigned char *d = (const unsigned char *)p;
    size_t i = 0;
    while (i < n) {
        unsigned char c = d[i];
        size_t need, k;
        unsigned char lo = 0x80, hi = 0xBF;
        if (c < 0x80) {
            sb_putc(b, (char)c);
            i++;
            continue;
        }
        if (c >= 0xC2 && c <= 0xDF) need = 1;
        else if (c >= 0xE0 && c <= 0xEF) {
            need = 2;
            if (c == 0xE0) lo = 0xA0;
            if (c == 0xED) hi = 0x9F;
        } else if (c >= 0xF0 && c <= 0xF4) {
            need = 3;
            if (c == 0xF0) lo = 0x90;
            if (c == 0xF4) hi = 0x8F;
        } else {
            sb_puts(b, "\xEF\xBF\xBD");
            i++;
            continue;
        }
        for (k = 1; k <= need; k++) {
            unsigned char lo_k = k == 1 ? lo : 0x80, hi_k = k == 1 ? hi : 0xBF;
            if (i + k >= n || d[i + k] < lo_k || d[i + k] > hi_k) break;
        }
        if (k > need) {
            sb_put(b, p + i, need + 1);
            i += need + 1;
        } else {
            sb_puts(b, "\xEF\xBF\xBD");
            i += k;
        }
    }
}

/* `base64.b64encode(...)` / `urlsafe_b64encode` of a text's UTF-8 bytes, with padding. */
static AV ahs_py_b64(AV text, int url) {
    static const char std_set[] =
        "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    static const char url_set[] =
        "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    const char *set = url ? url_set : std_set;
    const unsigned char *d;
    size_t n, k;
    SB out = {NULL, 0, 0};
    if (text.tag != AT_STR) ahs_fail("TypeError: `base64` needs a text, found %s", ahs_type_name(text));
    d = (const unsigned char *)text.u.s->data;
    n = text.u.s->len;
    for (k = 0; k + 2 < n; k += 3) {
        uint32_t w = ((uint32_t)d[k] << 16) | ((uint32_t)d[k + 1] << 8) | d[k + 2];
        sb_putc(&out, set[w >> 18]);
        sb_putc(&out, set[(w >> 12) & 63]);
        sb_putc(&out, set[(w >> 6) & 63]);
        sb_putc(&out, set[w & 63]);
    }
    if (n - k == 1) {
        uint32_t w = (uint32_t)d[k] << 16;
        sb_putc(&out, set[w >> 18]);
        sb_putc(&out, set[(w >> 12) & 63]);
        sb_puts(&out, "==");
    } else if (n - k == 2) {
        uint32_t w = ((uint32_t)d[k] << 16) | ((uint32_t)d[k + 1] << 8);
        sb_putc(&out, set[w >> 18]);
        sb_putc(&out, set[(w >> 12) & 63]);
        sb_putc(&out, set[(w >> 6) & 63]);
        sb_putc(&out, '=');
    }
    if (!out.p) sb_puts(&out, "");
    return sb_finish(&out);
}

/* `urllib.parse.quote(text, safe)`: letters, digits, `_.-~` and the safe ASCII marks stay,
   every other byte is `%XX`. */
static AV ahs_py_quote(AV text, AV safe) {
    size_t k;
    SB out = {NULL, 0, 0};
    if (text.tag != AT_STR) ahs_fail("TypeError: `quote` needs a text, found %s", ahs_type_name(text));
    if (safe.tag != AT_STR) ahs_fail("TypeError: `quote` needs a text, found %s", ahs_type_name(safe));
    for (k = 0; k < text.u.s->len; k++) {
        unsigned char b = (unsigned char)text.u.s->data[k];
        if (((b >= '0' && b <= '9') || (b >= 'a' && b <= 'z') || (b >= 'A' && b <= 'Z') ||
             (b && strchr("_.-~", b))) ||
            (b < 128 && b && memchr(safe.u.s->data, b, safe.u.s->len))) {
            sb_putc(&out, (char)b);
        } else {
            char hex[4];
            snprintf(hex, sizeof hex, "%%%02X", b);
            sb_puts(&out, hex);
        }
    }
    if (!out.p) sb_puts(&out, "");
    return sb_finish(&out);
}

static int ahs_hex_digit(char c) {
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'f') return c - 'a' + 10;
    if (c >= 'A' && c <= 'F') return c - 'A' + 10;
    return -1;
}

/* `urllib.parse.unquote`: `%XX` back to its byte; bytes that are no UTF-8 become U+FFFD. */
static AV ahs_py_unquote(AV text) {
    const char *s;
    size_t n, k = 0;
    SB bytes = {NULL, 0, 0}, out = {NULL, 0, 0};
    if (text.tag != AT_STR) ahs_fail("TypeError: `unquote` needs a text, found %s", ahs_type_name(text));
    s = text.u.s->data;
    n = text.u.s->len;
    while (k < n) {
        if (s[k] == '%' && k + 2 < n && ahs_hex_digit(s[k + 1]) >= 0 &&
            ahs_hex_digit(s[k + 2]) >= 0) {
            sb_putc(&bytes, (char)(ahs_hex_digit(s[k + 1]) * 16 + ahs_hex_digit(s[k + 2])));
            k += 3;
        } else {
            sb_putc(&bytes, s[k]);
            k++;
        }
    }
    sb_put_lossy_utf8(&out, bytes.p, bytes.len);
    free(bytes.p);
    if (!out.p) sb_puts(&out, "");
    return sb_finish(&out);
}

static int ahs_op_is(const AStr *op, const char *name) {
    size_t n = strlen(name);
    return op->len == n && memcmp(op->data, name, n) == 0;
}

static AV ahs_list_copy(AList *src);
static AV ahs_py_copy(AV v);
static AV ahs_py_deepcopy(AV v);

/* ---------------------------------------------------------------- hashes and random */

/* `hashlib`'s six digests (pysys.rs `digest`), written out so built programs need no library. */
typedef struct {
    uint64_t len;
    uint32_t h[8];
    uint64_t h64[8];
    unsigned char buf[128];
    size_t fill;
    int kind; /* 0 md5, 1 sha1, 2 sha224, 3 sha256, 4 sha384, 5 sha512 */
} AhsHash;

#define AHS_ROL32(x, n) (((x) << (n)) | ((x) >> (32 - (n))))
#define AHS_ROR32(x, n) (((x) >> (n)) | ((x) << (32 - (n))))
#define AHS_ROR64(x, n) (((x) >> (n)) | ((x) << (64 - (n))))

static void ahs_md5_block(uint32_t *h, const unsigned char *p) {
    static const uint32_t K[64] = {
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613,
        0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193,
        0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d,
        0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed,
        0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122,
        0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa,
        0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244,
        0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb,
        0xeb86d391};
    static const unsigned char R[64] = {7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22,
                                        5, 9,  14, 20, 5, 9,  14, 20, 5, 9,  14, 20, 5, 9,  14, 20,
                                        4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23,
                                        6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21};
    uint32_t w[16], a = h[0], b = h[1], c = h[2], d = h[3];
    int i;
    for (i = 0; i < 16; i++)
        w[i] = (uint32_t)p[4 * i] | ((uint32_t)p[4 * i + 1] << 8) | ((uint32_t)p[4 * i + 2] << 16) |
               ((uint32_t)p[4 * i + 3] << 24);
    for (i = 0; i < 64; i++) {
        uint32_t f, t;
        int g;
        if (i < 16) {
            f = (b & c) | (~b & d);
            g = i;
        } else if (i < 32) {
            f = (d & b) | (~d & c);
            g = (5 * i + 1) % 16;
        } else if (i < 48) {
            f = b ^ c ^ d;
            g = (3 * i + 5) % 16;
        } else {
            f = c ^ (b | ~d);
            g = (7 * i) % 16;
        }
        t = d;
        d = c;
        c = b;
        b = b + AHS_ROL32(a + f + K[i] + w[g], R[i]);
        a = t;
    }
    h[0] += a;
    h[1] += b;
    h[2] += c;
    h[3] += d;
}

static void ahs_sha1_block(uint32_t *h, const unsigned char *p) {
    uint32_t w[80], a = h[0], b = h[1], c = h[2], d = h[3], e = h[4];
    int i;
    for (i = 0; i < 16; i++)
        w[i] = ((uint32_t)p[4 * i] << 24) | ((uint32_t)p[4 * i + 1] << 16) |
               ((uint32_t)p[4 * i + 2] << 8) | (uint32_t)p[4 * i + 3];
    for (i = 16; i < 80; i++) w[i] = AHS_ROL32(w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16], 1);
    for (i = 0; i < 80; i++) {
        uint32_t f, k, t;
        if (i < 20) {
            f = (b & c) | (~b & d);
            k = 0x5a827999;
        } else if (i < 40) {
            f = b ^ c ^ d;
            k = 0x6ed9eba1;
        } else if (i < 60) {
            f = (b & c) | (b & d) | (c & d);
            k = 0x8f1bbcdc;
        } else {
            f = b ^ c ^ d;
            k = 0xca62c1d6;
        }
        t = AHS_ROL32(a, 5) + f + e + k + w[i];
        e = d;
        d = c;
        c = AHS_ROL32(b, 30);
        b = a;
        a = t;
    }
    h[0] += a;
    h[1] += b;
    h[2] += c;
    h[3] += d;
    h[4] += e;
}

static void ahs_sha256_block(uint32_t *h, const unsigned char *p) {
    static const uint32_t K[64] = {
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2};
    uint32_t w[64], v[8];
    int i;
    for (i = 0; i < 16; i++)
        w[i] = ((uint32_t)p[4 * i] << 24) | ((uint32_t)p[4 * i + 1] << 16) |
               ((uint32_t)p[4 * i + 2] << 8) | (uint32_t)p[4 * i + 3];
    for (i = 16; i < 64; i++) {
        uint32_t s0 = AHS_ROR32(w[i - 15], 7) ^ AHS_ROR32(w[i - 15], 18) ^ (w[i - 15] >> 3);
        uint32_t s1 = AHS_ROR32(w[i - 2], 17) ^ AHS_ROR32(w[i - 2], 19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16] + s0 + w[i - 7] + s1;
    }
    memcpy(v, h, sizeof v);
    for (i = 0; i < 64; i++) {
        uint32_t S1 = AHS_ROR32(v[4], 6) ^ AHS_ROR32(v[4], 11) ^ AHS_ROR32(v[4], 25);
        uint32_t ch = (v[4] & v[5]) ^ (~v[4] & v[6]);
        uint32_t t1 = v[7] + S1 + ch + K[i] + w[i];
        uint32_t S0 = AHS_ROR32(v[0], 2) ^ AHS_ROR32(v[0], 13) ^ AHS_ROR32(v[0], 22);
        uint32_t mj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
        uint32_t t2 = S0 + mj;
        v[7] = v[6];
        v[6] = v[5];
        v[5] = v[4];
        v[4] = v[3] + t1;
        v[3] = v[2];
        v[2] = v[1];
        v[1] = v[0];
        v[0] = t1 + t2;
    }
    for (i = 0; i < 8; i++) h[i] += v[i];
}

static void ahs_sha512_block(uint64_t *h, const unsigned char *p) {
    static const uint64_t K[80] = {
        0x428a2f98d728ae22ULL, 0x7137449123ef65cdULL, 0xb5c0fbcfec4d3b2fULL, 0xe9b5dba58189dbbcULL,
        0x3956c25bf348b538ULL, 0x59f111f1b605d019ULL, 0x923f82a4af194f9bULL, 0xab1c5ed5da6d8118ULL,
        0xd807aa98a3030242ULL, 0x12835b0145706fbeULL, 0x243185be4ee4b28cULL, 0x550c7dc3d5ffb4e2ULL,
        0x72be5d74f27b896fULL, 0x80deb1fe3b1696b1ULL, 0x9bdc06a725c71235ULL, 0xc19bf174cf692694ULL,
        0xe49b69c19ef14ad2ULL, 0xefbe4786384f25e3ULL, 0x0fc19dc68b8cd5b5ULL, 0x240ca1cc77ac9c65ULL,
        0x2de92c6f592b0275ULL, 0x4a7484aa6ea6e483ULL, 0x5cb0a9dcbd41fbd4ULL, 0x76f988da831153b5ULL,
        0x983e5152ee66dfabULL, 0xa831c66d2db43210ULL, 0xb00327c898fb213fULL, 0xbf597fc7beef0ee4ULL,
        0xc6e00bf33da88fc2ULL, 0xd5a79147930aa725ULL, 0x06ca6351e003826fULL, 0x142929670a0e6e70ULL,
        0x27b70a8546d22ffcULL, 0x2e1b21385c26c926ULL, 0x4d2c6dfc5ac42aedULL, 0x53380d139d95b3dfULL,
        0x650a73548baf63deULL, 0x766a0abb3c77b2a8ULL, 0x81c2c92e47edaee6ULL, 0x92722c851482353bULL,
        0xa2bfe8a14cf10364ULL, 0xa81a664bbc423001ULL, 0xc24b8b70d0f89791ULL, 0xc76c51a30654be30ULL,
        0xd192e819d6ef5218ULL, 0xd69906245565a910ULL, 0xf40e35855771202aULL, 0x106aa07032bbd1b8ULL,
        0x19a4c116b8d2d0c8ULL, 0x1e376c085141ab53ULL, 0x2748774cdf8eeb99ULL, 0x34b0bcb5e19b48a8ULL,
        0x391c0cb3c5c95a63ULL, 0x4ed8aa4ae3418acbULL, 0x5b9cca4f7763e373ULL, 0x682e6ff3d6b2b8a3ULL,
        0x748f82ee5defb2fcULL, 0x78a5636f43172f60ULL, 0x84c87814a1f0ab72ULL, 0x8cc702081a6439ecULL,
        0x90befffa23631e28ULL, 0xa4506cebde82bde9ULL, 0xbef9a3f7b2c67915ULL, 0xc67178f2e372532bULL,
        0xca273eceea26619cULL, 0xd186b8c721c0c207ULL, 0xeada7dd6cde0eb1eULL, 0xf57d4f7fee6ed178ULL,
        0x06f067aa72176fbaULL, 0x0a637dc5a2c898a6ULL, 0x113f9804bef90daeULL, 0x1b710b35131c471bULL,
        0x28db77f523047d84ULL, 0x32caab7b40c72493ULL, 0x3c9ebe0a15c9bebcULL, 0x431d67c49c100d4cULL,
        0x4cc5d4becb3e42b6ULL, 0x597f299cfc657e2aULL, 0x5fcb6fab3ad6faecULL, 0x6c44198c4a475817ULL};
    uint64_t w[80], v[8];
    int i, j;
    for (i = 0; i < 16; i++) {
        w[i] = 0;
        for (j = 0; j < 8; j++) w[i] = (w[i] << 8) | p[8 * i + j];
    }
    for (i = 16; i < 80; i++) {
        uint64_t s0 = AHS_ROR64(w[i - 15], 1) ^ AHS_ROR64(w[i - 15], 8) ^ (w[i - 15] >> 7);
        uint64_t s1 = AHS_ROR64(w[i - 2], 19) ^ AHS_ROR64(w[i - 2], 61) ^ (w[i - 2] >> 6);
        w[i] = w[i - 16] + s0 + w[i - 7] + s1;
    }
    memcpy(v, h, sizeof v);
    for (i = 0; i < 80; i++) {
        uint64_t S1 = AHS_ROR64(v[4], 14) ^ AHS_ROR64(v[4], 18) ^ AHS_ROR64(v[4], 41);
        uint64_t ch = (v[4] & v[5]) ^ (~v[4] & v[6]);
        uint64_t t1 = v[7] + S1 + ch + K[i] + w[i];
        uint64_t S0 = AHS_ROR64(v[0], 28) ^ AHS_ROR64(v[0], 34) ^ AHS_ROR64(v[0], 39);
        uint64_t mj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
        uint64_t t2 = S0 + mj;
        v[7] = v[6];
        v[6] = v[5];
        v[5] = v[4];
        v[4] = v[3] + t1;
        v[3] = v[2];
        v[2] = v[1];
        v[1] = v[0];
        v[0] = t1 + t2;
    }
    for (i = 0; i < 8; i++) h[i] += v[i];
}

static void ahs_hash_start(AhsHash *x, int kind) {
    static const uint32_t s224[8] = {0xc1059ed8, 0x367cd507, 0x3070dd17, 0xf70e5939,
                                     0xffc00b31, 0x68581511, 0x64f98fa7, 0xbefa4fa4};
    static const uint32_t s256[8] = {0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
                                     0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19};
    static const uint64_t s384[8] = {0xcbbb9d5dc1059ed8ULL, 0x629a292a367cd507ULL,
                                     0x9159015a3070dd17ULL, 0x152fecd8f70e5939ULL,
                                     0x67332667ffc00b31ULL, 0x8eb44a8768581511ULL,
                                     0xdb0c2e0d64f98fa7ULL, 0x47b5481dbefa4fa4ULL};
    static const uint64_t s512[8] = {0x6a09e667f3bcc908ULL, 0xbb67ae8584caa73bULL,
                                     0x3c6ef372fe94f82bULL, 0xa54ff53a5f1d36f1ULL,
                                     0x510e527fade682d1ULL, 0x9b05688c2b3e6c1fULL,
                                     0x1f83d9abfb41bd6bULL, 0x5be0cd19137e2179ULL};
    memset(x, 0, sizeof *x);
    x->kind = kind;
    if (kind == 0 || kind == 1) {
        x->h[0] = 0x67452301;
        x->h[1] = 0xefcdab89;
        x->h[2] = 0x98badcfe;
        x->h[3] = 0x10325476;
        x->h[4] = 0xc3d2e1f0;
    } else if (kind == 2) {
        memcpy(x->h, s224, sizeof s224);
    } else if (kind == 3) {
        memcpy(x->h, s256, sizeof s256);
    } else if (kind == 4) {
        memcpy(x->h64, s384, sizeof s384);
    } else {
        memcpy(x->h64, s512, sizeof s512);
    }
}

static size_t ahs_hash_block_len(const AhsHash *x) { return x->kind >= 4 ? 128 : 64; }

static void ahs_hash_block(AhsHash *x, const unsigned char *p) {
    if (x->kind == 0) ahs_md5_block(x->h, p);
    else if (x->kind == 1) ahs_sha1_block(x->h, p);
    else if (x->kind <= 3) ahs_sha256_block(x->h, p);
    else ahs_sha512_block(x->h64, p);
}

static void ahs_hash_add(AhsHash *x, const unsigned char *p, size_t n) {
    size_t bl = ahs_hash_block_len(x);
    x->len += n;
    while (n > 0) {
        size_t take = bl - x->fill;
        if (take > n) take = n;
        memcpy(x->buf + x->fill, p, take);
        x->fill += take;
        p += take;
        n -= take;
        if (x->fill == bl) {
            ahs_hash_block(x, x->buf);
            x->fill = 0;
        }
    }
}

/* The digest's bytes into `out` (up to 64); its length. */
static size_t ahs_hash_end(AhsHash *x, unsigned char *out) {
    size_t bl = ahs_hash_block_len(x), lenbytes = x->kind >= 4 ? 16 : 8, k, n;
    uint64_t bits = x->len * 8;
    unsigned char pad[144];
    size_t padn = bl - ((x->fill + 1 + lenbytes) % bl);
    if (padn == bl) padn = 0;
    memset(pad, 0, sizeof pad);
    pad[0] = 0x80;
    n = 1 + padn;
    for (k = 0; k < 8; k++) {
        if (x->kind == 0) pad[n + k] = (unsigned char)(bits >> (8 * k));
        else pad[n + lenbytes - 1 - k] = (unsigned char)(bits >> (8 * k));
    }
    ahs_hash_add(x, pad, n + lenbytes);
    if (x->kind == 0) {
        for (k = 0; k < 16; k++) out[k] = (unsigned char)(x->h[k / 4] >> (8 * (k % 4)));
        return 16;
    }
    if (x->kind <= 3) {
        size_t words = x->kind == 1 ? 5 : x->kind == 2 ? 7 : 8;
        for (k = 0; k < 4 * words; k++) out[k] = (unsigned char)(x->h[k / 4] >> (24 - 8 * (k % 4)));
        return 4 * words;
    } else {
        size_t words = x->kind == 4 ? 6 : 8;
        for (k = 0; k < 8 * words; k++)
            out[k] = (unsigned char)(x->h64[k / 8] >> (56 - 8 * (k % 8)));
        return 8 * words;
    }
}

static AV ahs_py_digest(AV kind, AV data) {
    static const char *const names[6] = {"md5", "sha1", "sha224", "sha256", "sha384", "sha512"};
    const AStr *k = ahs_lib_text(kind, "hashlib");
    const AStr *d = ahs_lib_text(data, "hashlib");
    int which = -1, i;
    AhsHash x;
    unsigned char out[64];
    char hex[129];
    size_t n, j;
    for (i = 0; i < 6; i++)
        if (ahs_op_is(k, names[i])) which = i;
    if (which < 0)
        ahs_fail("ValueError: unsupported hash type %.*s: md5, sha1, sha224, sha256, sha384 and "
                 "sha512 are there",
                 (int)k->len, k->data);
    ahs_hash_start(&x, which);
    ahs_hash_add(&x, (const unsigned char *)d->data, d->len);
    n = ahs_hash_end(&x, out);
    for (j = 0; j < n; j++) {
        hex[2 * j] = "0123456789abcdef"[out[j] >> 4];
        hex[2 * j + 1] = "0123456789abcdef"[out[j] & 15];
    }
    return ahs_str_new(hex, 2 * n);
}

/* `random`: CPython's Mersenne Twister, seeded as CPython seeds it (pysys.rs `Twister`), so a
   seeded program draws the numbers Python and the interpreter draw. */
typedef struct {
    uint32_t s[624];
    int at;
    int ready;
    int has_spare;
    double spare;
} AhsTwister;

static AhsTwister ahs_tw;

static void ahs_tw_plain(uint32_t seed) {
    int i;
    ahs_tw.s[0] = seed;
    for (i = 1; i < 624; i++)
        ahs_tw.s[i] = 1812433253u * (ahs_tw.s[i - 1] ^ (ahs_tw.s[i - 1] >> 30)) + (uint32_t)i;
    ahs_tw.at = 624;
    ahs_tw.ready = 1;
    ahs_tw.has_spare = 0;
}

static void ahs_tw_keyed(const uint32_t *key, size_t n) {
    uint32_t *s = ahs_tw.s;
    size_t i = 1, j = 0, k, rounds = n > 624 ? n : 624;
    ahs_tw_plain(19650218u);
    for (k = 0; k < rounds; k++) {
        s[i] = (s[i] ^ ((s[i - 1] ^ (s[i - 1] >> 30)) * 1664525u)) + key[j] + (uint32_t)j;
        i++;
        j++;
        if (i >= 624) {
            s[0] = s[623];
            i = 1;
        }
        if (j >= n) j = 0;
    }
    for (k = 0; k < 623; k++) {
        s[i] = (s[i] ^ ((s[i - 1] ^ (s[i - 1] >> 30)) * 1566083941u)) - (uint32_t)i;
        i++;
        if (i >= 624) {
            s[0] = s[623];
            i = 1;
        }
    }
    s[0] = 0x80000000u;
}

static void ahs_tw_from_int(uint64_t n) {
    uint32_t key[2];
    key[0] = (uint32_t)n;
    key[1] = (uint32_t)(n >> 32);
    ahs_tw_keyed(key, key[1] ? 2 : 1);
}

/* `random.seed("text")`: the text and its SHA-512, read as one large number. */
static void ahs_tw_from_text(const AStr *t) {
    AhsHash x;
    unsigned char dig[64];
    size_t n = t->len + 64, words, k;
    unsigned char *bytes = (unsigned char *)ahs_alloc(n);
    uint32_t *key;
    ahs_hash_start(&x, 5);
    ahs_hash_add(&x, (const unsigned char *)t->data, t->len);
    ahs_hash_end(&x, dig);
    memcpy(bytes, t->data, t->len);
    memcpy(bytes + t->len, dig, 64);
    /* reversed, then read four bytes at a time, each group's first byte highest */
    words = (n + 3) / 4;
    key = (uint32_t *)ahs_alloc(sizeof(uint32_t) * words);
    for (k = 0; k < words; k++) {
        uint32_t w = 0;
        size_t b, end = 4 * k + 4 < n ? 4 * k + 4 : n;
        for (b = end; b > 4 * k; b--) w = (w << 8) | bytes[n - b];
        key[k] = w;
    }
    while (words > 1 && key[words - 1] == 0) words--;
    ahs_tw_keyed(key, words);
    free(key);
    free(bytes);
}

static uint32_t ahs_tw_next(void) {
    uint32_t y;
    if (ahs_tw.at >= 624) {
        int k;
        for (k = 0; k < 624; k++) {
            uint32_t v;
            y = (ahs_tw.s[k] & 0x80000000u) | (ahs_tw.s[(k + 1) % 624] & 0x7fffffffu);
            v = ahs_tw.s[(k + 397) % 624] ^ (y >> 1);
            if (y & 1) v ^= 0x9908b0dfu;
            ahs_tw.s[k] = v;
        }
        ahs_tw.at = 0;
    }
    y = ahs_tw.s[ahs_tw.at++];
    y ^= y >> 11;
    y ^= (y << 7) & 0x9d2c5680u;
    y ^= (y << 15) & 0xefc60000u;
    return y ^ (y >> 18);
}

/* A run that never set a seed takes one from the clock, as the interpreter does. */
static void ahs_tw_ready(void) {
    if (!ahs_tw.ready) {
        static int count = 0;
        uint64_t seed = (uint64_t)time(NULL) * 1000003u ^ (uint64_t)clock() * 0x9e3779b97f4a7c15ULL ^
                        (uint64_t)(uintptr_t)&count ^ (uint64_t)(++count);
        ahs_tw_from_int(seed);
    }
}

static double ahs_tw_unit(void) {
    double a = (double)(ahs_tw_next() >> 5);
    double b = (double)(ahs_tw_next() >> 6);
    return (a * 67108864.0 + b) / 9007199254740992.0;
}

static uint64_t ahs_tw_bits(unsigned k) {
    if (k == 0) return 0;
    if (k <= 32) return (uint64_t)(ahs_tw_next() >> (32 - k));
    {
        uint64_t low = ahs_tw_next();
        return low | ((uint64_t)(ahs_tw_next() >> (64 - k)) << 32);
    }
}

static uint64_t ahs_tw_below(uint64_t n) {
    unsigned k = 0;
    uint64_t m = n;
    while (m) {
        k++;
        m >>= 1;
    }
    for (;;) {
        uint64_t r = ahs_tw_bits(k);
        if (r < n) return r;
    }
}

static int64_t ahs_rnd_int(AV v, const char *what) {
    if (v.tag == AT_INT) return v.u.i;
    if (v.tag == AT_BOOL) return v.u.b;
    ahs_fail("TypeError: `%s` needs a whole number, found %s", what, ahs_type_name(v));
}

static double ahs_rnd_float(AV v, const char *what) {
    if (v.tag == AT_INT) return (double)v.u.i;
    if (v.tag == AT_FLOAT) return v.u.f;
    ahs_fail("TypeError: `%s` needs a number, found %s", what, ahs_type_name(v));
}

/* `random.random()`. */
AHS_FN double ahs_py_rnd_random(void) {
    ahs_tw_ready();
    return ahs_tw_unit();
}

/* `random.randrange` and the others below one bound: 0 to n - 1. */
AHS_FN int64_t ahs_py_rnd_below(AV bound) {
    int64_t n = ahs_rnd_int(bound, "random");
    if (n <= 0) ahs_fail("ValueError: empty range for `random`");
    ahs_tw_ready();
    return (int64_t)ahs_tw_below((uint64_t)n);
}

AHS_FN int64_t ahs_py_rnd_below_i(int64_t n) {
    if (n <= 0) ahs_fail("ValueError: empty range for `random`");
    ahs_tw_ready();
    return (int64_t)ahs_tw_below((uint64_t)n);
}

static AV ahs_py_rnd_seed(AV a) {
    if (a.tag == AT_INT) {
        uint64_t n = a.u.i < 0 ? (uint64_t)0 - (uint64_t)a.u.i : (uint64_t)a.u.i;
        ahs_tw_from_int(n);
    } else if (a.tag == AT_BOOL) {
        ahs_tw_from_int(a.u.b ? 1 : 0);
    } else if (a.tag == AT_STR) {
        ahs_tw_from_text(a.u.s);
    } else if (a.tag == AT_UNIT) {
        ahs_tw.ready = 0;
        ahs_tw.has_spare = 0;
    } else {
        ahs_fail("TypeError: `random.seed` takes a whole number or a text, found %s",
                 ahs_type_name(a));
    }
    return ahs_unit();
}

static AV ahs_py_rnd_gauss(AV mu_v, AV sigma_v) {
    double mu = ahs_rnd_float(mu_v, "random.gauss"), sigma = ahs_rnd_float(sigma_v, "random.gauss");
    double z;
    ahs_tw_ready();
    if (ahs_tw.has_spare) {
        z = ahs_tw.spare;
        ahs_tw.has_spare = 0;
    } else {
        double turn = ahs_tw_unit() * 6.283185307179586;
        double far = sqrt(-2.0 * log(1.0 - ahs_tw_unit()));
        ahs_tw.spare = sin(turn) * far;
        ahs_tw.has_spare = 1;
        z = cos(turn) * far;
    }
    return ahs_float(mu + z * sigma);
}

/* `random.shuffle`'s new order of a list's items (the library writes them back). */
static AV ahs_py_rnd_shuffle(AV xs) {
    AV out;
    size_t i;
    if (xs.tag != AT_LIST) return ahs_list_new(0);
    out = ahs_list_copy(xs.u.l);
    ahs_tw_ready();
    for (i = out.u.l->len; i > 1; i--) {
        size_t j = (size_t)ahs_tw_below((uint64_t)i);
        AV t = out.u.l->items[i - 1];
        out.u.l->items[i - 1] = out.u.l->items[j];
        out.u.l->items[j] = t;
    }
    return out;
}

static AV ahs_py_rnd_sample(AV xs, AV kv) {
    size_t n = xs.tag == AT_LIST ? xs.u.l->len : 0, set_size = 21, i;
    int64_t k = ahs_rnd_int(kv, "random.sample");
    AV out;
    if (k < 0 || (uint64_t)k > (uint64_t)n)
        ahs_fail("ValueError: Sample larger than population or is negative");
    if (k > 5) {
        size_t p = 1;
        while (p < (size_t)k * 3) p *= 4;
        set_size += p;
    }
    ahs_tw_ready();
    out = ahs_list_new((size_t)k);
    if (n <= set_size) {
        AV *pool = (AV *)ahs_alloc(sizeof(AV) * (n ? n : 1));
        if (n) memcpy(pool, xs.u.l->items, sizeof(AV) * n);
        for (i = 0; i < (size_t)k; i++) {
            size_t j = (size_t)ahs_tw_below((uint64_t)(n - i));
            out.u.l->items[i] = ahs_retain(pool[j]);
            pool[j] = pool[n - i - 1];
        }
        free(pool);
    } else {
        unsigned char *taken = (unsigned char *)calloc(n, 1);
        if (!taken) ahs_fatal("out of memory");
        for (i = 0; i < (size_t)k; i++) {
            size_t j = (size_t)ahs_tw_below((uint64_t)n);
            while (taken[j]) j = (size_t)ahs_tw_below((uint64_t)n);
            taken[j] = 1;
            out.u.l->items[i] = ahs_retain(xs.u.l->items[j]);
        }
        free(taken);
    }
    out.u.l->len = (size_t)k;
    return out;
}

/* One order of `itertools.permutations`: the first `r` items the positions `at` name. */
static AV ahs_perm_tuple(AList *pool, const size_t *at, size_t r) {
    AV t = ahs_list_new(r);
    size_t i;
    for (i = 0; i < r; i++) t.u.l->items[i] = ahs_retain(pool->items[at[i]]);
    t.u.l->len = r;
    t.u.l->tuple = 1;
    return t;
}

/* `itertools.permutations(pool, r)`: every order of `r` items, in Python's order (`perm` in
   pysys.rs). */
static AV ahs_py_perm(AV poolv, AV rv) {
    AList *pool;
    size_t n, r, i, *at, *cycles;
    int64_t want;
    AV out;
    if (poolv.tag != AT_LIST) return ahs_list_new(0);
    pool = poolv.u.l;
    n = pool->len;
    want = rv.tag == AT_UNIT ? (int64_t)n : ahs_rnd_int(rv, "permutations");
    if (want < 0) ahs_fail("ValueError: r must be non-negative");
    out = ahs_list_new(0);
    if ((uint64_t)want > (uint64_t)n) return out;
    r = (size_t)want;
    at = (size_t *)ahs_alloc(sizeof(size_t) * (n ? n : 1));
    cycles = (size_t *)ahs_alloc(sizeof(size_t) * (r ? r : 1));
    for (i = 0; i < n; i++) at[i] = i;
    for (i = 0; i < r; i++) cycles[i] = n - i;
    ahs_list_push_move(out, ahs_perm_tuple(pool, at, r));
    while (n > 0) {
        size_t k = r;
        int more = 0;
        while (k > 0) {
            i = k - 1;
            cycles[i] -= 1;
            if (cycles[i] == 0) {
                size_t first = at[i], j;
                for (j = i; j + 1 < n; j++) at[j] = at[j + 1];
                at[n - 1] = first;
                cycles[i] = n - i;
                k--;
            } else {
                size_t j = n - cycles[i], t = at[i];
                at[i] = at[j];
                at[j] = t;
                ahs_list_push_move(out, ahs_perm_tuple(pool, at, r));
                more = 1;
                break;
            }
        }
        if (!more) break;
    }
    free(at);
    free(cycles);
    return out;
}

/* `itertools.combinations(pool, r)`: every choice of `r` items, in Python's order (`comb`
   in pysys.rs). */
static AV ahs_py_comb(AV poolv, AV rv) {
    AList *pool;
    size_t n, r, i, j, *at;
    int64_t want = ahs_rnd_int(rv, "combinations");
    AV out;
    if (want < 0) ahs_fail("ValueError: r must be non-negative");
    out = ahs_list_new(0);
    if (poolv.tag != AT_LIST) return out;
    pool = poolv.u.l;
    n = pool->len;
    if ((uint64_t)want > (uint64_t)n) return out;
    r = (size_t)want;
    at = (size_t *)ahs_alloc(sizeof(size_t) * (r ? r : 1));
    for (i = 0; i < r; i++) at[i] = i;
    ahs_list_push_move(out, ahs_perm_tuple(pool, at, r));
    for (;;) {
        size_t k = r;
        while (k > 0 && at[k - 1] == k - 1 + n - r) k--;
        if (k == 0) break;
        i = k - 1;
        at[i] += 1;
        for (j = i + 1; j < r; j++) at[j] = at[j - 1] + 1;
        ahs_list_push_move(out, ahs_perm_tuple(pool, at, r));
    }
    free(at);
    return out;
}

/* The operations of Python's library that work on values alone (`LIB_FN` in pysys.rs) and
   are built in; 1 with the answer in `*out`. */
static int ahs_py_lib_more(const AStr *op, AList *args, AV *out) {
    AV a0 = args->len > 0 ? args->items[0] : ahs_unit();
    AV a1 = args->len > 1 ? args->items[1] : ahs_unit();
    if (op->len > 4 && memcmp(op->data, "rnd_", 4) == 0) {
        if (ahs_op_is(op, "rnd_random")) *out = ahs_float(ahs_py_rnd_random());
        else if (ahs_op_is(op, "rnd_below")) *out = ahs_int(ahs_py_rnd_below(a0));
        else if (ahs_op_is(op, "rnd_seed")) *out = ahs_py_rnd_seed(a0);
        else if (ahs_op_is(op, "rnd_bits")) {
            int64_t k = ahs_rnd_int(a0, "random.getrandbits");
            if (k < 0 || k > 63) ahs_fail("ValueError: `random.getrandbits` gives 0 to 63 bits");
            ahs_tw_ready();
            *out = ahs_int((int64_t)ahs_tw_bits((unsigned)k));
        } else if (ahs_op_is(op, "rnd_gauss")) *out = ahs_py_rnd_gauss(a0, a1);
        else if (ahs_op_is(op, "rnd_shuffle")) *out = ahs_py_rnd_shuffle(a0);
        else if (ahs_op_is(op, "rnd_sample")) *out = ahs_py_rnd_sample(a0, a1);
        else return 0;
        return 1;
    }
    if (ahs_op_is(op, "copy")) {
        *out = ahs_py_copy(a0);
        return 1;
    }
    if (ahs_op_is(op, "perm")) {
        *out = ahs_py_perm(a0, a1);
        return 1;
    }
    if (ahs_op_is(op, "comb")) {
        *out = ahs_py_comb(a0, a1);
        return 1;
    }
    if (ahs_op_is(op, "deepcopy")) {
        *out = ahs_py_deepcopy(a0);
        return 1;
    }
    if (ahs_op_is(op, "digest") || ahs_op_is(op, "digest_text")) {
        *out = ahs_py_digest(a0, a1);
        return 1;
    }
    if (ahs_op_is(op, "strftime")) {
        *out = ahs_py_strftime(a0, a1);
        return 1;
    }
    if (ahs_op_is(op, "strptime")) {
        *out = ahs_py_strptime(a0, a1);
        return 1;
    }
    if (ahs_op_is(op, "moment")) {
        *out = ahs_py_moment(a0);
        return 1;
    }
    if (ahs_op_is(op, "moment_text")) {
        *out = ahs_py_moment_text(a0, a1, args->len > 2 ? args->items[2] : ahs_unit());
        return 1;
    }
    if (ahs_op_is(op, "days")) {
        int64_t y = py_date_int(a0), m = py_date_int(a1),
                d = py_date_int(args->len > 2 ? args->items[2] : ahs_unit());
        py_check_date(y, m, d);
        *out = ahs_int(py_days_from_civil(y, m, d));
        return 1;
    }
    if (ahs_op_is(op, "isocalendar")) {
        PyMoment m = py_moment_read(a0);
        int64_t y, w, d;
        py_iso_week(&m, &y, &w, &d);
        *out = ahs_list_new(3);
        ahs_list_push_move(*out, ahs_int(y));
        ahs_list_push_move(*out, ahs_int(w));
        ahs_list_push_move(*out, ahs_int(d));
        return 1;
    }
    if (ahs_op_is(op, "local_offset")) {
        if (a0.tag != AT_INT && a0.tag != AT_BOOL)
            ahs_fail("TypeError: `datetime` needs a whole number, found %s", ahs_type_name(a0));
        *out = ahs_int(py_local_offset(a0.tag == AT_INT ? a0.u.i : a0.u.b));
        return 1;
    }
    if (ahs_op_is(op, "utf8len")) {
        if (a0.tag == AT_STR)
            *out = ahs_int((int64_t)a0.u.s->len);
        else if (a0.tag == AT_LIST)
            *out = ahs_int((int64_t)a0.u.l->len);
        else
            ahs_fail("TypeError: `len` of bytes needs a text");
        return 1;
    }
    if (ahs_op_is(op, "b64encode") || ahs_op_is(op, "b64url") || ahs_op_is(op, "b64text") ||
        ahs_op_is(op, "b64urltext")) {
        *out = ahs_py_b64(a0, ahs_op_is(op, "b64url") || ahs_op_is(op, "b64urltext"));
        return 1;
    }
    if (ahs_op_is(op, "quote")) {
        *out = ahs_py_quote(a0, a1);
        return 1;
    }
    if (ahs_op_is(op, "unquote")) {
        *out = ahs_py_unquote(a0);
        return 1;
    }
    if (ahs_op_is(op, "percent")) {
        *out = ahs_py_percent(a0, a1);
        return 1;
    }
    if (ahs_op_is(op, "fmt")) {
        *out = ahs_py_fmt(a0, a1);
        return 1;
    }
    if (ahs_op_is(op, "keep")) {
        int k, j;
        if (a0.tag != AT_STR) ahs_fail("TypeError: `raise` needs a text, found %s", ahs_type_name(a0));
        for (k = 0; k < ahs_kept_n; k++) {
            if (ahs_key_eq(ahs_kept_msg[k].u.s, a0.u.s)) {
                ahs_release(ahs_kept_msg[k]);
                ahs_release(ahs_kept_fields[k]);
                for (j = k; j + 1 < ahs_kept_n; j++) {
                    ahs_kept_msg[j] = ahs_kept_msg[j + 1];
                    ahs_kept_fields[j] = ahs_kept_fields[j + 1];
                }
                ahs_kept_n--;
                k--;
            }
        }
        if (ahs_kept_n >= 64) {
            ahs_release(ahs_kept_msg[0]);
            ahs_release(ahs_kept_fields[0]);
            for (j = 0; j + 1 < ahs_kept_n; j++) {
                ahs_kept_msg[j] = ahs_kept_msg[j + 1];
                ahs_kept_fields[j] = ahs_kept_fields[j + 1];
            }
            ahs_kept_n--;
        }
        ahs_kept_msg[ahs_kept_n] = ahs_retain(a0);
        ahs_kept_fields[ahs_kept_n] = ahs_retain(a1);
        ahs_kept_n++;
        *out = ahs_unit();
        return 1;
    }
    if (ahs_op_is(op, "kept") || ahs_op_is(op, "kept_or")) {
        int k;
        if (a0.tag != AT_STR) ahs_fail("TypeError: `except` needs a text, found %s", ahs_type_name(a0));
        if (a1.tag != AT_STR) ahs_fail("TypeError: `except` needs a text, found %s", ahs_type_name(a1));
        for (k = 0; k < ahs_kept_n; k++) {
            size_t pos;
            if (!ahs_key_eq(ahs_kept_msg[k].u.s, a0.u.s)) continue;
            if (ahs_kept_fields[k].tag == AT_MAP &&
                ahs_map_find(ahs_kept_fields[k].u.m, a1.u.s, &pos)) {
                *out = ahs_retain(ahs_kept_fields[k].u.m->vals[pos]);
                return 1;
            }
            break;
        }
        if (ahs_op_is(op, "kept_or")) {
            *out = ahs_retain(a0);
            return 1;
        }
        {
            SB b = {NULL, 0, 0};
            AV text;
            sb_puts(&b, "AttributeError: this error has no attribute '");
            sb_put(&b, a1.u.s->data, a1.u.s->len);
            sb_puts(&b, "'; its text is ");
            sb_put_debug_quote(&b, a0.u.s);
            text = sb_finish(&b);
            ahs_fail("%.*s", (int)text.u.s->len, text.u.s->data);
        }
    }
    if (ahs_op_is(op, "holds_record")) {
        *out = ahs_bool(ahs_holds_record(a0));
        return 1;
    }
    if (ahs_op_is(op, "asdict")) {
        *out = ahs_as_dict(a0);
        return 1;
    }
    if (ahs_op_is(op, "int")) {
        *out = ahs_int_base(a0, a1);
        return 1;
    }
    if (ahs_op_is(op, "csv_parse")) {
        AV a2 = args->len > 2 ? args->items[2] : ahs_unit();
        *out = ahs_csv_parse(ahs_lib_text(a0, "csv.reader"), ahs_lib_text(a1, "csv.reader"),
                             ahs_lib_text(a2, "csv.reader"));
        return 1;
    }
    if (ahs_op_is(op, "csv_line")) {
        AV a2 = args->len > 2 ? args->items[2] : ahs_unit();
        int64_t quoting;
        const AStr *delim = ahs_lib_text(a1, "csv.writer");
        if (a2.tag == AT_INT) quoting = a2.u.i;
        else if (a2.tag == AT_BOOL) quoting = a2.u.b;
        else ahs_fail("TypeError: `csv` needs a whole number, found %s", ahs_type_name(a2));
        *out = ahs_csv_line(a0, delim, quoting);
        return 1;
    }
    if (ahs_op_is(op, "isabs")) {
        const AStr *p = ahs_lib_text(a0, "os.path.isabs");
        int abs_path = p->len > 0 && p->data[0] == '/';
#ifdef _WIN32
        if (p->len >= 3 && p->data[1] == ':' && (p->data[2] == '/' || p->data[2] == '\\'))
            abs_path = 1;
#endif
        *out = ahs_bool(abs_path);
        return 1;
    }
    if (ahs_op_is(op, "inf")) {
        *out = ahs_float(INFINITY);
        return 1;
    }
    if (ahs_op_is(op, "nan")) {
        *out = ahs_float(NAN);
        return 1;
    }
    return 0;
}

AHS_FN AV ahs_f___py_str(AV v) {
    SB b = {NULL, 0, 0};
    if (v.tag == AT_STR) return ahs_retain(v);
    if (v.tag == AT_INT) {
        /* Its digits written from the end, then made a text in one step. */
        char digits[24];
        size_t at = sizeof digits;
        uint64_t m = v.u.i < 0 ? 0 - (uint64_t)v.u.i : (uint64_t)v.u.i;
        do {
            digits[--at] = (char)('0' + m % 10);
            m /= 10;
        } while (m);
        if (v.u.i < 0) digits[--at] = '-';
        return ahs_str_new(digits + at, sizeof digits - at);
    }
    sb_put_py(&b, v, 0);
    return sb_finish(&b);
}

AHS_FN AV ahs_f___py_repr(AV v) {
    SB b = {NULL, 0, 0};
    sb_put_py(&b, v, 1);
    return sb_finish(&b);
}

/* `sys.stdout.write(text)` and `sys.stderr.write(text)`: the text as it is. */
AHS_FN AV ahs_f___py_out(AV v) {
    if (v.tag != AT_STR) ahs_fail("`sys.stdout.write` needs a text, found %s", ahs_type_name(v));
    fwrite(v.u.s->data, 1, v.u.s->len, stdout);
    ahs_any_output = 1;
    return ahs_unit();
}

AHS_FN AV ahs_f___py_err(AV v) {
    if (v.tag != AT_STR) ahs_fail("`sys.stderr.write` needs a text, found %s", ahs_type_name(v));
    fflush(stdout);
    fwrite(v.u.s->data, 1, v.u.s->len, stderr);
    return ahs_unit();
}

AHS_FN AV ahs_to_str(AV v) {
    SB b = {NULL, 0, 0};
    if (v.tag == AT_STR) return ahs_retain(v);
    sb_put_value(&b, v, 0);
    return sb_finish(&b);
}

/* print(a, b, ...): values separated by one space, then a newline. */
static SB ahs_line = {NULL, 0, 0};
static int ahs_any_output = 0;
AHS_FN void ahs_print_part(AV v, int first) {
    if (!first) sb_putc(&ahs_line, ' ');
    sb_put_value(&ahs_line, v, 0);
}
/* Registers an owned slot so a caught error can release it. */
AHS_FN void ahs_root(AV *slot) {
    if (ahs_roots_len == ahs_roots_cap) {
        ahs_roots_cap = ahs_roots_cap ? ahs_roots_cap * 2 : 64;
        ahs_roots = (AV **)ahs_realloc(ahs_roots, ahs_roots_cap * sizeof(AV *));
    }
    ahs_roots[ahs_roots_len++] = slot;
}

/* Releases the most recently registered slot, which must be `slot`. */
AHS_FN void ahs_unroot(AV *slot) {
    if (!ahs_roots_len || ahs_roots[ahs_roots_len - 1] != slot)
        ahs_fatal("internal error: unbalanced value roots");
    ahs_roots_len--;
    ahs_release(*slot);
}

AHS_FN void ahs_try_enter(AhsTry *h, int recover_only) {
    h->prev = ahs_try_top;
    h->recover_only = recover_only;
    h->mark = ahs_roots_len;
    h->depth = ahs_call_depth;
    h->err = ahs_unit();
    ahs_try_top = h;
}

static void ahs_unwind(AhsTry *h, char *msg, size_t n, int heap) {
    ahs_try_top = h->prev;
    h->err = ahs_str_new(msg, n);
    if (heap) free(msg);
    while (ahs_roots_len > h->mark) {
        AV *slot = ahs_roots[--ahs_roots_len];
        ahs_release(*slot);
        *slot = ahs_unit();
    }
    ahs_call_depth = h->depth;
    if (!ahs_in_worker) ahs_line.len = 0;
    longjmp(h->jb, 1);
}

/* `raise v` / `fırlat v`: fails with `v` rendered as `str(v)` does. */
AHS_FN AHS_NORETURN void ahs_raise(AV v) {
    AV s = ahs_to_str(v);
    size_t n = s.u.s->len;
    char *msg = (char *)ahs_alloc(n + 1);
    memcpy(msg, s.u.s->data, n);
    msg[n] = 0;
    ahs_release(s);
    ahs_raising_user = 1;
    ahs_fail_msg(msg, n);
}

AHS_FN void ahs_print_end(void) {
    sb_putc(&ahs_line, '\n');
    fwrite(ahs_line.p, 1, ahs_line.len, stdout);
    ahs_line.len = 0;
    ahs_any_output = 1;
}

/* The entry function's result. `ahsare run` shows it as a last line, `Return value: ...`; a
   built program prints that line only when the command that started it asks for it by
   AHSARE_SHOW_RETURN=1, so a program run by its own name prints what it always printed. */
AHS_FN void ahs_entry_result(AV v) {
    const char *show = getenv("AHSARE_SHOW_RETURN");
    if (show && show[0] == '1' && v.tag != AT_UNIT) {
        SB b = {NULL, 0, 0};
        sb_puts(&b, "Return value: ");
        sb_put_value(&b, v, 0);
        sb_putc(&b, '\n');
        fwrite(b.p, 1, b.len, stdout);
        free(b.p);
    }
    ahs_release(v);
}

/* String interpolation "a{x}b". */
AHS_FN void ahs_sb_value(SB *b, AV v) { sb_put_value(b, v, 0); }
AHS_FN void ahs_sb_lit(SB *b, const char *s, size_t n) { sb_put(b, s, n); }
AHS_FN AV ahs_sb_finish(SB *b) { return sb_finish(b); }

/* ---------------------------------------------------------------- equality & ordering */

static int ahs_str_cmp(AStr *a, AStr *b) {
    size_t n = a->len < b->len ? a->len : b->len;
    int c = memcmp(a->data, b->data, n);
    if (c) return c < 0 ? -1 : 1;
    return a->len < b->len ? -1 : (a->len > b->len ? 1 : 0);
}

static double ahs_as_number(AV v) {
    return v.tag == AT_INT ? (double)v.u.i : v.tag == AT_BOOL ? (double)v.u.b : v.u.f;
}

static int ahs_is_number(AV v) {
    return v.tag == AT_INT || v.tag == AT_FLOAT || v.tag == AT_BOOL;
}

/* The kind of a value by Python's name for it (`kind_name` in pyrt.rs). */
static const char *ahs_kind_name(AV v) {
    switch (v.tag) {
    case AT_UNIT: return "NoneType";
    case AT_INT: case AT_BIG: return "int";
    case AT_FLOAT: return "float";
    case AT_BOOL: return "bool";
    case AT_STR: return "str";
    case AT_LIST: return v.u.l->tuple ? "tuple" : "list";
    case AT_MAP:
        return v.u.m->kind == AK_SET ? "set" : v.u.m->kind == AK_FROZEN ? "frozenset"
             : v.u.m->kind == AK_COUNTER ? "Counter" : "dict";
    case AT_MODEL: return v.u.d->name;
    default: return ahs_type_name(v);
    }
}

/* Equality by Python's rules (value.rs, `python_equal`). */
AHS_FN int ahs_cmp_if(int op, int64_t i, double f);
AHS_FN int ahs_cmp_fi(int op, double f, int64_t i);

static int ahs_py_equal(AV a, AV b, int depth) {
    size_t k, pos;
    if (depth > 1000) ahs_fail("Maximum call depth exceeded in a comparison");
    if (__builtin_expect(a.tag == AT_BIG || b.tag == AT_BIG, 0)) {
        if (a.tag == AT_BIG && b.tag == AT_BIG) return big_cmp(a, b) == 0;
        return ahs_is_big_pair(a, b) && big_order_num(a, b) == 0;
    }
    if (a.tag != b.tag && ahs_is_number(a) && ahs_is_number(b)) {
        if (a.tag != AT_FLOAT && b.tag != AT_FLOAT)
            return (a.tag == AT_BOOL ? a.u.b : a.u.i) == (b.tag == AT_BOOL ? b.u.b : b.u.i);
        /* 0 is AHS_EQ, named further down. */
        if (a.tag == AT_INT) return ahs_cmp_if(0, a.u.i, b.u.f);
        if (b.tag == AT_INT) return ahs_cmp_if(0, b.u.i, a.u.f);
        return ahs_as_number(a) == ahs_as_number(b);
    }
    if (a.tag != b.tag) return 0;
    switch (a.tag) {
    case AT_BIG:
        return big_cmp(a, b) == 0;
    case AT_UNIT:
        return 1;
    case AT_INT:
        return a.u.i == b.u.i;
    case AT_FLOAT:
        return a.u.f == b.u.f;
    case AT_BOOL:
        return a.u.b == b.u.b;
    case AT_STR:
        return ahs_str_cmp(a.u.s, b.u.s) == 0;
    case AT_LIST:
        if (a.u.l == b.u.l) return 1;
        if (a.u.l->len != b.u.l->len || a.u.l->tuple != b.u.l->tuple) return 0;
        for (k = 0; k < a.u.l->len; k++)
            if (!ahs_py_equal(a.u.l->items[k], b.u.l->items[k], depth + 1)) return 0;
        return 1;
    case AT_MAP:
        if (a.u.m == b.u.m) return 1;
        if (a.u.m->len != b.u.m->len || AHS_IS_SET(a) != AHS_IS_SET(b)) return 0;
        for (k = 0; k < a.u.m->len; k++) {
            if (!ahs_map_find(b.u.m, a.u.m->keys[k].u.s, &pos)) return 0;
            if (!ahs_py_equal(a.u.m->vals[k], b.u.m->vals[pos], depth + 1)) return 0;
        }
        return 1;
    case AT_MODEL:
        if (a.u.d == b.u.d) return 1;
        if (strcmp(a.u.d->name, b.u.d->name) || a.u.d->n != b.u.d->n) return 0;
        {
            AV how = ahs_told_apart(a.u.d->name);
            if (how.tag == AT_BOOL && how.u.b) return 0;
            if (how.tag == AT_UNIT) ahs_own_equality(a.u.d->name);
            if (how.tag == AT_LIST) {
                for (k = 0; k < how.u.l->len; k++) {
                    const AStr *f = how.u.l->items[k].u.s;
                    if (!ahs_py_equal(a.u.d->vals[ahs_field_at(a.u.d, f)],
                                      b.u.d->vals[ahs_field_at(b.u.d, f)], depth + 1))
                        return 0;
                }
                return 1;
            }
        }
        for (k = 0; k < a.u.d->n; k++) {
            if (strcmp(a.u.d->names[k], b.u.d->names[k])) return 0;
            if (!ahs_py_equal(a.u.d->vals[k], b.u.d->vals[k], depth + 1)) return 0;
        }
        return 1;
    case AT_QTY:
        return a.u.q->raw == b.u.q->raw && ahs_dim_eq(a.u.q->dim, b.u.q->dim) &&
               strcmp(a.u.q->label, b.u.q->label) == 0;
    }
    return 0;
}

/* Structural equality (`derive(PartialEq)`): Int and Float differ inside collections. */
static int ahs_struct_eq(AV a, AV b) {
    size_t k;
    if (ahs_py_order) return ahs_py_equal(a, b, 0);
    if (a.tag == AT_BIG && b.tag == AT_BIG) return big_cmp(a, b) == 0;
    if (a.tag != b.tag) return 0;
    switch (a.tag) {
    case AT_BIG:
        return big_cmp(a, b) == 0;
    case AT_UNIT:
        return 1;
    case AT_INT:
        return a.u.i == b.u.i;
    case AT_FLOAT:
        return a.u.f == b.u.f;
    case AT_BOOL:
        return a.u.b == b.u.b;
    case AT_STR:
        return ahs_str_cmp(a.u.s, b.u.s) == 0;
    case AT_LIST:
        if (a.u.l->len != b.u.l->len) return 0;
        for (k = 0; k < a.u.l->len; k++)
            if (!ahs_struct_eq(a.u.l->items[k], b.u.l->items[k])) return 0;
        return 1;
    case AT_MAP:
        if (a.u.m->len != b.u.m->len) return 0;
        ahs_map_sort(a.u.m);
        ahs_map_sort(b.u.m);
        for (k = 0; k < a.u.m->len; k++) {
            if (!ahs_struct_eq(a.u.m->keys[k], b.u.m->keys[k])) return 0;
            if (!ahs_struct_eq(a.u.m->vals[k], b.u.m->vals[k])) return 0;
        }
        return 1;
    case AT_MODEL:
        if (strcmp(a.u.d->name, b.u.d->name) || a.u.d->n != b.u.d->n) return 0;
        for (k = 0; k < a.u.d->n; k++) {
            if (strcmp(a.u.d->names[k], b.u.d->names[k])) return 0;
            if (!ahs_struct_eq(a.u.d->vals[k], b.u.d->vals[k])) return 0;
        }
        return 1;
    case AT_QTY:
        return a.u.q->raw == b.u.q->raw && ahs_dim_eq(a.u.q->dim, b.u.q->dim) &&
               strcmp(a.u.q->label, b.u.q->label) == 0;
    }
    return 0;
}

enum { AHS_EQ, AHS_NE, AHS_LT, AHS_LE, AHS_GT, AHS_GE };
static const char *ahs_cmp_names[] = {"==", "!=", "<", "<=", ">", ">="};

static int ahs_apply_ord(int op, int ord) {
    switch (op) {
    case AHS_EQ:
        return ord == 0;
    case AHS_NE:
        return ord != 0;
    case AHS_LT:
        return ord < 0;
    case AHS_LE:
        return ord <= 0;
    case AHS_GT:
        return ord > 0;
    default:
        return ord >= 0;
    }
}

static int ahs_apply_f64(int op, double l, double r) {
    switch (op) {
    case AHS_EQ:
        return l == r;
    case AHS_NE:
        return l != r;
    case AHS_LT:
        return l < r;
    case AHS_LE:
        return l <= r;
    case AHS_GT:
        return l > r;
    default:
        return l >= r;
    }
}

/* `==`, `!=`, `<`, ... with the interpreter's rules (numbers compare across Int/Float). */
AHS_FN AV ahs_cmp(int op, AV a, AV b) {
    if (a.tag == AT_INT && b.tag == AT_INT)
        return ahs_bool(ahs_apply_ord(op, a.u.i < b.u.i ? -1 : (a.u.i > b.u.i)));
    if (a.tag == AT_INT && b.tag == AT_FLOAT) return ahs_bool(ahs_cmp_if(op, a.u.i, b.u.f));
    if (a.tag == AT_FLOAT && b.tag == AT_INT) return ahs_bool(ahs_cmp_fi(op, a.u.f, b.u.i));
    if (__builtin_expect(ahs_is_big_pair(a, b), 0)) {
        if ((a.tag == AT_FLOAT && isnan(a.u.f)) || (b.tag == AT_FLOAT && isnan(b.u.f)))
            return ahs_bool(op == AHS_NE);
        return ahs_bool(ahs_apply_ord(op, big_order_num(a, b)));
    }
    if ((a.tag == AT_INT || a.tag == AT_FLOAT) && (b.tag == AT_INT || b.tag == AT_FLOAT)) {
        double l = a.tag == AT_INT ? (double)a.u.i : a.u.f;
        double r = b.tag == AT_INT ? (double)b.u.i : b.u.f;
        return ahs_bool(ahs_apply_f64(op, l, r));
    }
    if (a.tag == AT_STR && b.tag == AT_STR)
        return ahs_bool(ahs_apply_ord(op, ahs_str_cmp(a.u.s, b.u.s)));
    if (a.tag == AT_QTY && b.tag == AT_QTY) {
        if (!ahs_dim_eq(a.u.q->dim, b.u.q->dim))
            ahs_dim_mismatch(a.u.q->dim, b.u.q->dim, ahs_cmp_names[op]);
        return ahs_bool(ahs_apply_f64(op, a.u.q->raw, b.u.q->raw));
    }
    if (a.tag == AT_QTY && (b.tag == AT_INT || b.tag == AT_FLOAT) &&
        !ahs_dim_scalar(a.u.q->dim)) {
        static const int none[7] = {0, 0, 0, 0, 0, 0, 0};
        ahs_dim_mismatch(a.u.q->dim, none, ahs_cmp_names[op]);
    }
    if (b.tag == AT_QTY && (a.tag == AT_INT || a.tag == AT_FLOAT) &&
        !ahs_dim_scalar(b.u.q->dim)) {
        static const int none[7] = {0, 0, 0, 0, 0, 0, 0};
        ahs_dim_mismatch(none, b.u.q->dim, ahs_cmp_names[op]);
    }
    if (op == AHS_EQ) return ahs_bool(ahs_struct_eq(a, b));
    if (op == AHS_NE) return ahs_bool(!ahs_struct_eq(a, b));
    if (AHS_IS_SET(a) && AHS_IS_SET(b)) {
        /* Whether one set lies in the other. */
        AMap *in = op == AHS_LT || op == AHS_LE ? a.u.m : b.u.m;
        AMap *of = op == AHS_LT || op == AHS_LE ? b.u.m : a.u.m;
        size_t k, pos;
        if (in->len > of->len || (in->len == of->len && (op == AHS_LT || op == AHS_GT)))
            return ahs_bool(0);
        for (k = 0; k < in->len; k++)
            if (!ahs_map_find(of, in->keys[k].u.s, &pos)) return ahs_bool(0);
        return ahs_bool(1);
    }
    if (ahs_py_order && a.tag == AT_LIST && b.tag == AT_LIST && a.u.l->tuple != b.u.l->tuple)
        ahs_fail("Cannot compare a %s and a %s with `%s`", ahs_kind_name(a), ahs_kind_name(b),
                 ahs_cmp_names[op]);
    if (ahs_py_order && a.tag == AT_LIST && b.tag == AT_LIST) {
        /* By the first items that differ, as Python orders lists. */
        size_t k, n = a.u.l->len < b.u.l->len ? a.u.l->len : b.u.l->len;
        for (k = 0; k < n; k++)
            if (!ahs_struct_eq(a.u.l->items[k], b.u.l->items[k]))
                return ahs_cmp(op, a.u.l->items[k], b.u.l->items[k]);
        return ahs_bool(ahs_apply_ord(
            op, a.u.l->len < b.u.l->len ? -1 : (a.u.l->len > b.u.l->len)));
    }
    if (ahs_py_order && ahs_is_number(a) && ahs_is_number(b)) {
        if (a.tag == AT_BOOL) a = ahs_int(a.u.b);
        if (b.tag == AT_BOOL) b = ahs_int(b.u.b);
        return ahs_cmp(op, a, b);
    }
    if (a.tag == AT_BOOL && b.tag == AT_BOOL)
        ahs_fail("Cannot apply `%s` to booleans", ahs_cmp_names[op]);
    ahs_fail("Cannot compare %s and %s with `%s`", ahs_type_name(a), ahs_type_name(b),
             ahs_cmp_names[op]);
}

static int ahs_loose_eq(AV a, AV b) { return ahs_cmp(AHS_EQ, a, b).u.b; }

/* The truth of a condition: a Bool, a number other than zero, or a non-empty String, List or
   Map is true; the empty value `()` is false and a record is true. */
static int ahs_has_truth(AV v) {
    return v.tag == AT_BOOL || v.tag == AT_INT || v.tag == AT_FLOAT || v.tag == AT_STR ||
           v.tag == AT_LIST || v.tag == AT_MAP || v.tag == AT_UNIT || v.tag == AT_MODEL;
}

AHS_FN bool ahs_truth(AV v) {
    switch (v.tag) {
    case AT_BOOL:
        return v.u.b;
    case AT_INT:
        return v.u.i != 0;
    case AT_FLOAT:
        return v.u.f != 0.0;
    case AT_STR:
        return v.u.s->len != 0;
    case AT_LIST:
        return v.u.l->len != 0;
    case AT_MAP:
        return v.u.m->len != 0;
    case AT_UNIT:
        return false;
    case AT_MODEL:
    case AT_BIG:
        return true;
    default:
        ahs_fail("Expected a condition (Bool, number, String, List or Map), found %s",
                 ahs_type_name(v));
    }
    return false;
}

/* Sort classes and the total order used by sorted / sort / min / max / binary_search. */
static int ahs_rank(AV v) {
    switch (v.tag) {
    case AT_INT:
    case AT_BIG:
    case AT_FLOAT:
        return 0;
    case AT_QTY:
        return 1;
    case AT_STR:
        return 2;
    case AT_BOOL:
        /* Python's `True` and `False` are the numbers 1 and 0: they sort among numbers. */
        return ahs_py_order ? 0 : 3;
    case AT_LIST:
        return 4;
    default:
        return -1;
    }
}

static int cmp_int_float(int64_t i, double f) {
    const double two63 = 9223372036854775808.0;
    double fl;
    int64_t fi;
    if (f >= two63) return -1;
    if (f < -two63) return 1;
    fl = floor(f);
    fi = (int64_t)fl;
    if (i < fi) return -1;
    if (i > fi) return 1;
    return f > fl ? -1 : 0;
}

/* `i op f` exactly (`int_float_cmp` in value.rs): an Int past 2^53 is not made a Float. */
AHS_FN int ahs_cmp_if(int op, int64_t i, double f) {
    if ((i >= -(INT64_C(1) << 53) && i <= (INT64_C(1) << 53)) || f != f)
        return ahs_apply_f64(op, (double)i, f);
    return ahs_apply_ord(op, cmp_int_float(i, f));
}
AHS_FN int ahs_cmp_fi(int op, double f, int64_t i) {
    if ((i >= -(INT64_C(1) << 53) && i <= (INT64_C(1) << 53)) || f != f)
        return ahs_apply_f64(op, f, (double)i);
    return ahs_apply_ord(op, -cmp_int_float(i, f));
}

static int ahs_total_order(AV a, AV b) {
    size_t k, n;
    if (__builtin_expect(ahs_py_order && (a.tag == AT_BOOL) != (b.tag == AT_BOOL), 0)) {
        if (a.tag == AT_BOOL && (b.tag == AT_INT || b.tag == AT_FLOAT)) a = ahs_int(a.u.b);
        if (b.tag == AT_BOOL && (a.tag == AT_INT || a.tag == AT_FLOAT)) b = ahs_int(b.u.b);
    }
    if (a.tag == AT_INT && b.tag == AT_INT) return a.u.i < b.u.i ? -1 : (a.u.i > b.u.i);
    if (__builtin_expect(ahs_is_big_pair(a, b), 0)) return big_order_num(a, b);
    if (a.tag == AT_INT && b.tag == AT_FLOAT) return cmp_int_float(a.u.i, b.u.f);
    if (a.tag == AT_FLOAT && b.tag == AT_INT) return -cmp_int_float(b.u.i, a.u.f);
    if (a.tag == AT_FLOAT && b.tag == AT_FLOAT) return a.u.f < b.u.f ? -1 : (a.u.f > b.u.f);
    if (a.tag == AT_STR && b.tag == AT_STR) return ahs_str_cmp(a.u.s, b.u.s);
    if (a.tag == AT_BOOL && b.tag == AT_BOOL) return (int)a.u.b - (int)b.u.b;
    if (a.tag == AT_QTY && b.tag == AT_QTY) {
        char da[96], db[96];
        int c;
        if (ahs_dim_eq(a.u.q->dim, b.u.q->dim))
            return a.u.q->raw < b.u.q->raw ? -1 : (a.u.q->raw > b.u.q->raw);
        ahs_dim_debug(a.u.q->dim, da, sizeof da);
        ahs_dim_debug(b.u.q->dim, db, sizeof db);
        c = strcmp(da, db);
        return c < 0 ? -1 : (c > 0);
    }
    if (a.tag == AT_LIST && b.tag == AT_LIST) {
        n = a.u.l->len < b.u.l->len ? a.u.l->len : b.u.l->len;
        for (k = 0; k < n; k++) {
            int c = ahs_total_order(a.u.l->items[k], b.u.l->items[k]);
            if (c) return c;
        }
        return a.u.l->len < b.u.l->len ? -1 : (a.u.l->len > b.u.l->len);
    }
    return ahs_rank(a) < ahs_rank(b) ? -1 : (ahs_rank(a) > ahs_rank(b));
}

static int ahs_unorderable(AV v) {
    size_t k;
    if (v.tag == AT_FLOAT) return isnan(v.u.f);
    if (v.tag == AT_QTY) return isnan(v.u.q->raw);
    if (v.tag == AT_LIST) {
        for (k = 0; k < v.u.l->len; k++)
            if (ahs_unorderable(v.u.l->items[k])) return 1;
        return 0;
    }
    return ahs_rank(v) < 0;
}

static void ahs_check_orderable(const AV *items, size_t n, const char *what) {
    size_t k;
    if (!n) return;
    for (k = 0; k < n; k++) {
        if (ahs_rank(items[k]) != ahs_rank(items[0]) || ahs_rank(items[0]) < 0 ||
            ahs_unorderable(items[k]) ||
            (items[0].tag == AT_QTY && !ahs_dim_eq(items[0].u.q->dim, items[k].u.q->dim)))
            ahs_fail("`%s` cannot order %s and %s values", what, ahs_type_name(items[0]),
                     ahs_type_name(items[k]));
    }
}

/* Stable merge sort with the total order; `keyed` orders `[key, element]` pairs by their
 * key alone. */
static void ahs_merge_sort(AV *a, AV *tmp, size_t n, int keyed) {
    size_t mid, i, j, k;
    if (n < 2) return;
    mid = n / 2;
    ahs_merge_sort(a, tmp, mid, keyed);
    ahs_merge_sort(a + mid, tmp, n - mid, keyed);
    i = 0;
    j = mid;
    k = 0;
    while (i < mid && j < n) {
        int c = keyed ? ahs_total_order(a[j].u.l->items[0], a[i].u.l->items[0])
                      : ahs_total_order(a[j], a[i]);
        tmp[k++] = c < 0 ? a[j++] : a[i++];
    }
    while (i < mid) tmp[k++] = a[i++];
    while (j < n) tmp[k++] = a[j++];
    memcpy(a, tmp, sizeof(AV) * n);
}

static void ahs_sort_i64(int64_t *a, int64_t *tmp, size_t n) {
    size_t mid, i, j, k;
    if (n <= 16) {
        for (i = 1; i < n; i++) {
            int64_t x = a[i];
            for (j = i; j > 0 && a[j - 1] > x; j--) a[j] = a[j - 1];
            a[j] = x;
        }
        return;
    }
    mid = n / 2;
    ahs_sort_i64(a, tmp, mid);
    ahs_sort_i64(a + mid, tmp, n - mid);
    if (a[mid - 1] <= a[mid]) return;
    i = 0;
    j = mid;
    k = 0;
    while (i < mid && j < n) tmp[k++] = a[j] < a[i] ? a[j++] : a[i++];
    while (i < mid) tmp[k++] = a[i++];
    while (j < n) tmp[k++] = a[j++];
    memcpy(a, tmp, sizeof(int64_t) * n);
}

/* `sorted(xs)`, `xs.sort()`: a list of whole numbers alone is sorted as plain int64_t in the
   room of `tmp` (two of them fit in one AV), the rest by the total order (docs/DESIGN_V190.md). */
static void ahs_sort_items(AV *a, AV *tmp, size_t n) {
    size_t k;
    int64_t *v = (int64_t *)tmp;
    for (k = 0; k < n; k++)
        if (a[k].tag != AT_INT) {
            ahs_merge_sort(a, tmp, n, 0);
            return;
        }
    for (k = 0; k < n; k++) v[k] = a[k].u.i;
    ahs_sort_i64(v, v + n, n);
    for (k = 0; k < n; k++) a[k].u.i = v[k];
}

/* ---------------------------------------------------------------- copy-on-write */

static AV ahs_list_copy(AList *src) {
    AV out = ahs_list_new(src->len);
    size_t k;
    for (k = 0; k < src->len; k++) out.u.l->items[k] = ahs_retain(src->items[k]);
    out.u.l->len = src->len;
    return out;
}

static AV ahs_map_copy(AMap *src) {
    AV out = ahs_map_new();
    size_t k;
    AMap *m = out.u.m;
    m->cap = src->len ? src->len : 4;
    m->keys = (AV *)ahs_realloc(m->keys, sizeof(AV) * m->cap);
    m->vals = (AV *)ahs_realloc(m->vals, sizeof(AV) * m->cap);
    for (k = 0; k < src->len; k++) {
        m->keys[k] = ahs_retain(src->keys[k]);
        m->vals[k] = ahs_retain(src->vals[k]);
    }
    m->len = src->len;
    m->sorted = src->sorted;
    m->kind = src->kind;
    m->settled = src->settled;
    m->room = src->room;
    m->gone = src->gone;
    return out;
}

static AV ahs_model_copy(AModel *src) {
    AV out;
    size_t k;
    AModel *d = (AModel *)ahs_alloc(sizeof(AModel));
    d->rc = 1;
    d->name = src->name;
    d->n = src->n;
    d->names = src->names;
    d->vals = (AV *)ahs_alloc(sizeof(AV) * (src->n ? src->n : 1));
    for (k = 0; k < src->n; k++) d->vals[k] = ahs_retain(src->vals[k]);
    out.tag = AT_MODEL;
    out.u.d = d;
    return out;
}
/* ---------------------------------------------------------------- copy and deepcopy */

/* `copy.copy`: a new list (a tuple stays one), map or record holding the same items. */
static AV ahs_py_copy(AV v) {
    AV out;
    switch (v.tag) {
    case AT_LIST:
        /* a tuple never changes: Python's copy is the same object */
        if (v.u.l->tuple) return ahs_retain(v);
        out = ahs_list_copy(v.u.l);
        return out;
    case AT_MAP:
        if (v.u.m->kind == AK_FROZEN) return ahs_retain(v);
        return ahs_map_copy(v.u.m);
    case AT_MODEL:
        return ahs_model_copy(v.u.d);
    default:
        return ahs_retain(v);
    }
}

/* What `copy.deepcopy` has already copied: the original's address and its copy (borrowed). */
typedef struct {
    const void **from;
    AV *to;
    size_t cap, len;
} AhsMemo;

static size_t ahs_memo_slot(const AhsMemo *m, const void *p) {
    size_t h = ((size_t)(uintptr_t)p >> 4) * (size_t)0x9e3779b97f4a7c15ULL, mask = m->cap - 1;
    size_t k = h & mask;
    while (m->from[k] && m->from[k] != p) k = (k + 1) & mask;
    return k;
}

static void ahs_memo_put(AhsMemo *m, const void *p, AV to) {
    size_t k;
    if (2 * (m->len + 1) > m->cap) {
        AhsMemo bigger;
        size_t j;
        bigger.cap = m->cap ? m->cap * 2 : 16;
        bigger.len = 0;
        bigger.from = (const void **)calloc(bigger.cap, sizeof(void *));
        bigger.to = (AV *)ahs_alloc(sizeof(AV) * bigger.cap);
        if (!bigger.from) ahs_fatal("out of memory");
        for (j = 0; j < m->cap; j++)
            if (m->from[j]) {
                k = ahs_memo_slot(&bigger, m->from[j]);
                bigger.from[k] = m->from[j];
                bigger.to[k] = m->to[j];
                bigger.len++;
            }
        free(m->from);
        free(m->to);
        *m = bigger;
    }
    k = ahs_memo_slot(m, p);
    if (!m->from[k]) m->len++;
    m->from[k] = p;
    m->to[k] = to;
}

static AV ahs_deep(AV v, AhsMemo *memo) {
    const void *at;
    AV own;
    size_t k;
    if (v.tag == AT_LIST) at = v.u.l;
    else if (v.tag == AT_MAP) at = v.u.m;
    else if (v.tag == AT_MODEL) at = v.u.d;
    else return ahs_retain(v);
    if (memo->cap) {
        size_t slot = ahs_memo_slot(memo, at);
        if (memo->from[slot]) return ahs_retain(memo->to[slot]);
    }
    if (v.tag == AT_LIST && v.u.l->tuple) {
        /* Python's rule: the same tuple when every item's copy is that item */
        AList *l = v.u.l;
        AV fresh = ahs_list_new(l->len);
        int kept = 1;
        for (k = 0; k < l->len; k++) {
            AV x = l->items[k];
            fresh.u.l->items[k] = ahs_deep(x, memo);
            fresh.u.l->len = k + 1;
            if (ahs_is_heap(x) && (x.tag == AT_LIST || x.tag == AT_MAP || x.tag == AT_MODEL) &&
                fresh.u.l->items[k].u.rc != x.u.rc)
                kept = 0;
        }
        if (kept) {
            ahs_release(fresh);
            own = ahs_retain(v);
        } else {
            fresh.u.l->tuple = 1;
            own = fresh;
        }
        ahs_memo_put(memo, at, own);
        return own;
    }
    own = v.tag == AT_MAP ? ahs_map_copy(v.u.m) : ahs_py_copy(v);
    ahs_memo_put(memo, at, own);
    if (own.tag == AT_LIST) {
        AList *l = own.u.l;
        for (k = 0; k < l->len; k++) {
            AV x = l->items[k];
            if (x.tag == AT_LIST || x.tag == AT_MAP || x.tag == AT_MODEL) {
                l->items[k] = ahs_deep(x, memo);
                ahs_release(x);
            }
        }
    } else if (own.tag == AT_MAP) {
        AMap *m = own.u.m;
        for (k = 0; k < m->len; k++) {
            AV x = m->vals[k];
            if (x.tag == AT_LIST || x.tag == AT_MAP || x.tag == AT_MODEL) {
                m->vals[k] = ahs_deep(x, memo);
                ahs_release(x);
            }
        }
    } else {
        AModel *d = own.u.d;
        for (k = 0; k < d->n; k++) {
            AV x = d->vals[k];
            if (x.tag == AT_LIST || x.tag == AT_MAP || x.tag == AT_MODEL) {
                d->vals[k] = ahs_deep(x, memo);
                ahs_release(x);
            }
        }
    }
    return own;
}

/* `copy.deepcopy`: every collection inside copied once, however many names it has. */
static AV ahs_py_deepcopy(AV v) {
    AhsMemo memo = {NULL, NULL, 0, 0};
    AV out = ahs_deep(v, &memo);
    free(memo.from);
    free(memo.to);
    return out;
}


/* Makes `*slot` the only reference to its collection, copying it if it is shared. */
AHS_FN void ahs_own_copy(AV *slot) {
    AV copy;
    if (!ahs_is_heap(*slot) || *slot->u.rc == 1) return;
    switch (slot->tag) {
    case AT_LIST:
        copy = ahs_list_copy(slot->u.l);
        copy.u.l->tuple = slot->u.l->tuple;
        break;
    case AT_MAP:
        copy = ahs_map_copy(slot->u.m);
        break;
    case AT_MODEL:
        copy = ahs_model_copy(slot->u.d);
        break;
    default:
        return; /* strings are immutable */
    }
    ahs_release(*slot);
    *slot = copy;
}

/* Before the collection in `*slot` is changed. By Python's rules every holder names the one
   object and sees the change (docs/DESIGN_V69.md); otherwise the change is this holder's. */
AHS_FN void ahs_own(AV *slot) {
    if (!ahs_py_order) ahs_own_copy(slot);
}

/* ---------------------------------------------------------------- maps */

/* Maps this small are searched entry by entry and have no table. */
#define AHS_MAP_SMALL 8

/* A short key byte by byte; a longer one (an encoded number or tuple) eight bytes a step,
   then mixed so the low bits (the slot) depend on every byte. */
static uint32_t ahs_key_hash(const AStr *key) {
    const unsigned char *p = (const unsigned char *)key->data;
    size_t n = key->len;
    uint64_t h = 0x9E3779B97F4A7C15ull ^ (uint64_t)n, w;
    if (n < 8) {
        uint32_t f = 2166136261u;
        while (n--) f = (f ^ *p++) * 16777619u;
        return f;
    }
    while (n >= 8) {
        memcpy(&w, p, 8);
        h = (h ^ w) * 0xff51afd7ed558ccdull;
        h ^= h >> 32;
        p += 8;
        n -= 8;
    }
    if (n) {
        /* Byte by byte: a partial copy into `w` read back whole stalls the processor. */
        w = 0;
        while (n--) w = (w << 8) | p[n];
        h = (h ^ w) * 0xff51afd7ed558ccdull;
    }
    h ^= h >> 29;
    h *= 0xc4ceb9fe1a85ec53ull;
    h ^= h >> 32;
    return (uint32_t)h;
}

static int ahs_key_eq(const AStr *a, const AStr *b) {
    return a == b || (a->len == b->len && memcmp(a->data, b->data, a->len) == 0);
}

/* Builds the table of positions for the entries as they stand. */
static void ahs_map_index(AMap *m) {
    size_t cap = 32, k, mask;
    while (cap < m->len * 2 + 2) cap *= 2;
    free(m->idx);
    m->idx = (uint32_t *)ahs_alloc(sizeof(uint32_t) * cap);
    memset(m->idx, 0, sizeof(uint32_t) * cap);
    m->idx_cap = cap;
    mask = cap - 1;
    for (k = 0; k < m->len; k++) {
        size_t i = ahs_key_hash(m->keys[k].u.s) & mask;
        while (m->idx[i]) i = (i + 1) & mask;
        m->idx[i] = (uint32_t)(k + 1);
    }
}

/* The position of `key`, when the map has it. */
static int ahs_map_find(AMap *m, const AStr *key, size_t *pos) {
    size_t i, mask;
    if (m->len <= AHS_MAP_SMALL) {
        for (i = 0; i < m->len; i++)
            if (ahs_key_eq(m->keys[i].u.s, key)) {
                *pos = i;
                return 1;
            }
        return 0;
    }
    if (!m->idx) ahs_map_index(m);
    mask = m->idx_cap - 1;
    for (i = ahs_key_hash(key) & mask; m->idx[i]; i = (i + 1) & mask)
        if (ahs_key_eq(m->keys[m->idx[i] - 1].u.s, key)) {
            *pos = m->idx[i] - 1;
            return 1;
        }
    return 0;
}

static AV ahs_by_object(void) {
    if (!ahs_object_classes_set) {
        ahs_object_classes = ahs_map_new();
        ahs_object_classes_set = 1;
    }
    return ahs_object_classes;
}
/* What tells two objects of a class apart (`value::tell_apart`): `true` the object, a list
   those fields, `()` an `__eq__` that does more, `false` their values. */
static AV ahs_told_apart(const char *name) {
    size_t pos;
    AV key, how = ahs_bool(false);
    if (!ahs_object_classes_set) return how;
    key = ahs_str_new(name, strlen(name));
    if (ahs_map_find(ahs_object_classes.u.m, key.u.s, &pos)) how = ahs_object_classes.u.m->vals[pos];
    ahs_release(key);
    return how;
}
static int ahs_field_at(AModel *d, const AStr *name) {
    size_t k;
    for (k = 0; k < d->n; k++)
        if (!strcmp(d->names[k], name->data)) return (int)k;
    ahs_fail("internal: no field `%s`", name->data);
}
static void ahs_own_equality(const char *name) {
    ahs_fail("The `__eq__` of `%s` does more than compare fields, and it is not called for objects "
             "inside a collection, a set or a dict key: compare the objects one by one "
             "(`any(x == y for y in ys)`)", name);
}

/* Below this many entries a removed key closes its gap and keeps the order (the table is
   built again on the next search); above it the last entry fills the gap. */
#define AHS_MAP_KEEP_ORDER 64

/* Removes the entry at `pos` of an owned map that has its table, in constant time: its slot
   leaves the table (the entries after it in the same run move back, so no search stops
   early), and the last entry moves into the gap, its slot updated. The map is then no longer
   in key order unless the last entry was the one removed; `ahs_map_sort` restores the order
   before anything reads the entries in sequence. */
static void ahs_map_take(AMap *m, size_t pos) {
    size_t mask = m->idx_cap - 1, last = m->len - 1, i, j;
    for (i = ahs_key_hash(m->keys[pos].u.s) & mask; m->idx[i] != (uint32_t)(pos + 1); i = (i + 1) & mask) {
    }
    for (j = (i + 1) & mask; m->idx[j]; j = (j + 1) & mask) {
        size_t h = ahs_key_hash(m->keys[m->idx[j] - 1].u.s) & mask;
        /* The entry at `j` may move to `i` when its home `h` is not cyclically in (i, j]. */
        int stays = i <= j ? (h > i && h <= j) : (h > i || h <= j);
        if (!stays) {
            m->idx[i] = m->idx[j];
            i = j;
        }
    }
    m->idx[i] = 0;
    ahs_release(m->keys[pos]);
    ahs_release(m->vals[pos]);
    if (pos != last) {
        for (i = ahs_key_hash(m->keys[last].u.s) & mask; m->idx[i] != (uint32_t)(last + 1); i = (i + 1) & mask) {
        }
        m->idx[i] = (uint32_t)(pos + 1);
        m->keys[pos] = m->keys[last];
        m->vals[pos] = m->vals[last];
        m->sorted = 0;
    }
    m->len--;
}

/* Puts the entries in the bytewise order of their keys (a merge sort of the positions; the
   keys of a map differ, so the order is unique). */
static uint32_t *ahs_set_walk(AMap *m);
static void ahs_map_sort(AMap *m) {
    uint32_t *a, *b, *t;
    AV *keys, *vals;
    size_t n = m->len, width, lo;
    if (ahs_py_order) {
        if (m->kind != AK_SET && m->kind != AK_FROZEN) return;
        if (m->settled || !(a = ahs_set_walk(m))) return;
        b = NULL;
        m->settled = 1;
        goto place;
    }
    if (m->sorted) return;
    a = (uint32_t *)ahs_alloc(sizeof(uint32_t) * n);
    b = (uint32_t *)ahs_alloc(sizeof(uint32_t) * n);
    for (lo = 0; lo < n; lo++) a[lo] = (uint32_t)lo;
    for (width = 1; width < n; width *= 2) {
        for (lo = 0; lo < n; lo += 2 * width) {
            size_t mid = lo + width < n ? lo + width : n;
            size_t hi = lo + 2 * width < n ? lo + 2 * width : n;
            size_t i = lo, j = mid, k = lo;
            while (i < mid && j < hi)
                b[k++] = ahs_str_cmp(m->keys[a[j]].u.s, m->keys[a[i]].u.s) < 0 ? a[j++] : a[i++];
            while (i < mid) b[k++] = a[i++];
            while (j < hi) b[k++] = a[j++];
        }
        t = a;
        a = b;
        b = t;
    }
place:
    keys = (AV *)ahs_alloc(sizeof(AV) * m->cap);
    vals = (AV *)ahs_alloc(sizeof(AV) * m->cap);
    for (lo = 0; lo < n; lo++) {
        keys[lo] = m->keys[a[lo]];
        vals[lo] = m->vals[a[lo]];
    }
    free(a);
    free(b);
    free(m->keys);
    free(m->vals);
    m->keys = keys;
    m->vals = vals;
    free(m->idx);
    m->idx = NULL;
    m->idx_cap = 0;
    m->sorted = 1;
}

static size_t ahs_set_table_for(size_t want) {
    size_t size = 8;
    while (size <= want) size *= 2;
    return size;
}
/* The size of the hash table CPython would have for this set (`table_size` in dict.rs). */
static size_t ahs_set_table_size(const AMap *m) {
    size_t size = m->room;
    for (;;) {
        size_t used = ((size - 1) * 3 + 4) / 5;
        if (used > m->len + m->gone) return size;
        size = ahs_set_table_for(used > 50000 ? used * 2 : used * 4);
    }
}
/* The order CPython walks a set of whole numbers: that of its hash table, filled one by one
   (`set_walk` in dict.rs). NULL for members of another kind. */
static void ahs_set_place(uint32_t *table, size_t size, const int64_t *hashes, uint32_t e) {
    size_t mask = size - 1;
    uint64_t perturb = (uint64_t)hashes[e];
    size_t i = (size_t)perturb & mask, at;
    for (;;) {
        size_t row = i + 9 <= mask ? 9 : 0;
        for (at = i; at <= i + row; at++)
            if (table[at] == UINT32_MAX) {
                table[at] = e;
                return;
            }
        perturb >>= 5;
        i = (i * 5 + 1 + (size_t)perturb) & mask;
    }
}
static uint32_t *ahs_set_walk(AMap *m) {
    size_t n = m->len, size = m->gone ? ahs_set_table_size(m) : m->room, k, at;
    int64_t *hashes;
    uint32_t *table, *order;
    for (k = 0; k < n; k++) {
        const AStr *s = m->keys[k].u.s;
        if (s->len != 18 || s->data[0] != 0 || s->data[1] != 'i') return NULL;
    }
    hashes = (int64_t *)ahs_alloc(sizeof(int64_t) * (n ? n : 1));
    for (k = 0; k < n; k++) {
        AV v = ahs_key_value(m->keys[k]);
        uint64_t size_of = v.u.i < 0 ? 0 - (uint64_t)v.u.i : (uint64_t)v.u.i;
        int64_t h = (int64_t)(size_of % (((uint64_t)1 << 61) - 1));
        if (v.u.i < 0) h = -h;
        hashes[k] = h == -1 ? -2 : h;
    }
    table = (uint32_t *)ahs_alloc(sizeof(uint32_t) * size);
    for (k = 0; k < size; k++) table[k] = UINT32_MAX;
    for (k = 0; k < n; k++) {
        size_t used = k + 1;
        ahs_set_place(table, size, hashes, (uint32_t)k);
        if (used * 5 >= (size - 1) * 3) {
            size_t want = used > 50000 ? used * 2 : used * 4, was = size;
            uint32_t *old = table;
            size = 8;
            while (size <= want) size *= 2;
            table = (uint32_t *)ahs_alloc(sizeof(uint32_t) * size);
            for (at = 0; at < size; at++) table[at] = UINT32_MAX;
            for (at = 0; at < was; at++)
                if (old[at] != UINT32_MAX) ahs_set_place(table, size, hashes, old[at]);
            free(old);
        }
    }
    order = (uint32_t *)ahs_alloc(sizeof(uint32_t) * (n ? n : 1));
    for (at = 0, k = 0; at < size; at++)
        if (table[at] != UINT32_MAX) order[k++] = table[at];
    free(table);
    free(hashes);
    return order;
}

static void ahs_set_room_for(AMap *m, const AMap *other) {
    size_t size = m->len ? ahs_set_table_size(m) : 8, all = m->len + other->len;
    m->room = all * 5 >= (size - 1) * 3 ? ahs_set_table_for(all * 2) : size;
    m->settled = 0;
}

/* Inserts or replaces `key` -> `val` (both borrowed) in an owned map. */
/* Adds a key the map does not hold (a reference of its own to key and value); answers its
   position. */
static size_t ahs_map_add_new(AMap *m, AV key, AV val) {
    if (m->len == m->cap) {
        m->cap *= 2;
        m->keys = (AV *)ahs_realloc(m->keys, sizeof(AV) * m->cap);
        m->vals = (AV *)ahs_realloc(m->vals, sizeof(AV) * m->cap);
    }
    if (m->sorted && m->len && ahs_str_cmp(m->keys[m->len - 1].u.s, key.u.s) > 0) m->sorted = 0;
    m->settled = 0;
    m->keys[m->len] = ahs_retain(key);
    m->vals[m->len] = ahs_retain(val);
    m->len++;
    if (m->idx) {
        if (m->len * 2 + 2 > m->idx_cap) {
            ahs_map_index(m);
        } else {
            size_t mask = m->idx_cap - 1, i = ahs_key_hash(key.u.s) & mask;
            while (m->idx[i]) i = (i + 1) & mask;
            m->idx[i] = (uint32_t)m->len;
        }
    }
    return m->len - 1;
}

AHS_FN void ahs_map_set(AV map, AV key, AV val) {
    AMap *m = map.u.m;
    size_t pos;
    if (ahs_map_find(m, key.u.s, &pos)) {
        ahs_store(&m->vals[pos], val);
        return;
    }
    ahs_map_add_new(m, key, val);
}

/* Map keys that are not texts (docs/DESIGN_V30.md), as `map_keys.rs` keeps them: a text that
   begins with the byte 0, then `i` and 16 hex digits for a whole number (sign bit flipped, so
   the texts sort as the numbers), `f` and 16 for a Float, `n` for (), `l` and the items for a
   list, each item's own key with the bytes 1 and 2 escaped by a 2 and ended by a 1; `s` for a
   text that itself begins with the byte 0. */
static int ahs_key_plain(const AStr *s) { return s->len == 0 || s->data[0] != 0; }

static void sb_init(SB *b) {
    b->p = NULL;
    b->len = b->cap = 0;
}

/* `v` as 16 lower-case hex digits, the most significant first (no NUL); two digits a step,
   as a whole-number key is written on every lookup. */
static void ahs_hex16(char *out, uint64_t v) {
    static const char pairs[513] =
        "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f"
        "202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f"
        "404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f"
        "606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f"
        "808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f"
        "a0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebf"
        "c0c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedf"
        "e0e1e2e3e4e5e6e7e8e9eaebecedeeeff0f1f2f3f4f5f6f7f8f9fafbfcfdfeff";
    int k;
    for (k = 7; k >= 0; k--) {
        memcpy(out + 2 * k, pairs + 2 * (v & 255), 2);
        v >>= 8;
    }
}

static void ahs_key_int(SB *b, int64_t n) {
    char key[18];
    key[0] = 0;
    key[1] = 'i';
    ahs_hex16(key + 2, (uint64_t)n ^ (1ULL << 63));
    sb_put(b, key, 18);
}

/* The object behind each key that stands for one. */
static AV ahs_object_keys = {0};
static int ahs_object_keys_set = 0;
static void ahs_key_enc(SB *b, AV v);

/* Keeps the object a key stands for: reading the key gives it back. */
static void ahs_key_remember(SB *b, size_t from, AV v) {
    AV text = ahs_str_new(b->p + from, b->len - from);
    size_t pos;
    if (!ahs_object_keys_set) {
        ahs_object_keys = ahs_map_new();
        ahs_object_keys_set = 1;
    }
    if (!ahs_map_find(ahs_object_keys.u.m, text.u.s, &pos)) ahs_map_set(ahs_object_keys, text, v);
    ahs_release(text);
}

/* One item of a key made of several, and its end. */
static void ahs_key_part(SB *b, AV it) {
    SB one;
    AV text;
    size_t j;
    /* A number, a Bool, () and a text with no byte 1 or 2 write no byte that needs its
       escape: they go in directly, without a text of their own. */
    if (it.tag == AT_INT || it.tag == AT_BOOL || it.tag == AT_UNIT || it.tag == AT_FLOAT ||
        (it.tag == AT_STR && !memchr(it.u.s->data, 1, it.u.s->len) &&
         !memchr(it.u.s->data, 2, it.u.s->len))) {
        ahs_key_enc(b, it);
        sb_putc(b, 1);
        return;
    }
    sb_init(&one);
    ahs_key_enc(&one, it);
    text = sb_finish(&one);
    for (j = 0; j < text.u.s->len; j++) {
        char c = text.u.s->data[j];
        if (c == 1 || c == 2) sb_putc(b, 2);
        sb_putc(b, c);
    }
    ahs_release(text);
    sb_putc(b, 1);
}

static void ahs_key_enc(SB *b, AV v) {
    size_t k;
    switch (v.tag) {
    case AT_STR:
        if (!ahs_key_plain(v.u.s)) {
            sb_putc(b, 0);
            sb_putc(b, 's');
        }
        sb_put(b, v.u.s->data, v.u.s->len);
        return;
    case AT_INT: ahs_key_int(b, v.u.i); return;
    case AT_BIG:
        /* Never a key an Int has: those fit 64 bits. */
        sb_putc(b, 0);
        sb_putc(b, 'g');
        sb_put_big(b, v.u.g);
        return;
    case AT_BOOL: ahs_key_int(b, v.u.b ? 1 : 0); return;
    case AT_FLOAT: {
        double f = v.u.f;
        uint64_t bits, ordered;
        char hex[17];
        if (f == floor(f) && fabs(f) < 9.0e18) {
            ahs_key_int(b, (int64_t)f);
            return;
        }
        memcpy(&bits, &f, sizeof bits);
        ordered = (bits >> 63) ? ~bits : (bits | (1ULL << 63));
        ahs_hex16(hex, ordered);
        sb_putc(b, 0);
        sb_putc(b, 'f');
        sb_put(b, hex, 16);
        return;
    }
    case AT_UNIT:
        sb_putc(b, 0);
        sb_putc(b, 'n');
        return;
    case AT_LIST:
        sb_putc(b, 0);
        sb_putc(b, 'l');
        for (k = 0; k < v.u.l->len; k++) ahs_key_part(b, v.u.l->items[k]);
        return;
    case AT_MAP: {
        /* A `frozenset`: its members, in an order of their own. */
        AV keys = ahs_list_new(v.u.m->len), sorted;
        size_t from = b->len;
        for (k = 0; k < v.u.m->len; k++) ahs_list_push_move(keys, ahs_retain(v.u.m->keys[k]));
        sorted = ahs_f_sorted(keys);
        ahs_release(keys);
        sb_putc(b, 0);
        sb_putc(b, 't');
        for (k = 0; k < sorted.u.l->len; k++) {
            const AStr *s = sorted.u.l->items[k].u.s;
            size_t j;
            for (j = 0; j < s->len; j++) {
                if (s->data[j] == 1 || s->data[j] == 2) sb_putc(b, 2);
                sb_putc(b, s->data[j]);
            }
            sb_putc(b, 1);
        }
        ahs_release(sorted);
        ahs_key_remember(b, from, v);
        return;
    }
    case AT_MODEL: {
        AV how = ahs_told_apart(v.u.d->name);
        size_t from = b->len;
        sb_putc(b, 0);
        sb_putc(b, 'o');
        if (how.tag == AT_UNIT) ahs_own_equality(v.u.d->name);
        if (how.tag == AT_BOOL && how.u.b) {
            char hex[20];
            snprintf(hex, sizeof hex, "%llx", (unsigned long long)(uintptr_t)v.u.d);
            sb_puts(b, hex);
        } else {
            sb_puts(b, v.u.d->name);
            sb_putc(b, 1);
            if (how.tag == AT_LIST)
                for (k = 0; k < how.u.l->len; k++)
                    ahs_key_part(b, v.u.d->vals[ahs_field_at(v.u.d, how.u.l->items[k].u.s)]);
            else
                for (k = 0; k < v.u.d->n; k++) ahs_key_part(b, v.u.d->vals[k]);
        }
        ahs_key_remember(b, from, v);
        return;
    }
    default:
        ahs_fail("Map key must be a string, a number, a Bool or a list of these, found %s",
                 ahs_type_name(v));
    }
}

/* 1 when every part of `v` can be a key; else 0, with the first part that cannot in `*bad`. */
static int ahs_keyable(AV v, AV *bad) {
    size_t k;
    static int depth = 0;
    if (AHS_IS_SET(v)) return 1;
    switch (v.tag) {
    case AT_MODEL: {
        AV how;
        int fine = 1;
        if (!ahs_py_order) {
            *bad = v;
            return 0;
        }
        how = ahs_told_apart(v.u.d->name);
        if (how.tag != AT_BOOL || how.u.b) return 1;
        if (depth > 200) {
            depth = 0;
            ahs_fail("Maximum call depth exceeded: a map key that holds itself");
        }
        depth++;
        for (k = 0; k < v.u.d->n && fine; k++) fine = ahs_keyable(v.u.d->vals[k], bad);
        depth--;
        return fine;
    }
    case AT_STR: case AT_INT: case AT_BOOL: case AT_FLOAT: case AT_UNIT: case AT_BIG: return 1;
    case AT_LIST:
        for (k = 0; k < v.u.l->len; k++)
            if (!ahs_keyable(v.u.l->items[k], bad)) return 0;
        return 1;
    default:
        *bad = v;
        return 0;
    }
}

/* The text a value is kept under as a key: a reference of its own. */
static AV ahs_key_owned(AV k) {
    SB b;
    AV bad;
    if (k.tag == AT_STR && ahs_key_plain(k.u.s)) return ahs_retain(k);
    if (k.tag == AT_INT) {
        /* The key `ahs_key_int` writes, made a text in one step. */
        char key[18];
        key[0] = 0;
        key[1] = 'i';
        ahs_hex16(key + 2, (uint64_t)k.u.i ^ (1ULL << 63));
        return ahs_str_new(key, 18);
    }
    if (!ahs_keyable(k, &bad))
        ahs_fail("Map key must be a string, a number, a Bool or a list of these, found %s",
                 ahs_type_name(bad));
    sb_init(&b);
    ahs_key_enc(&b, k);
    return sb_finish(&b);
}

/* Room for the key of a whole number written where a lookup can read it. */
typedef struct {
    uint64_t room[(sizeof(AStr) + 24) / sizeof(uint64_t) + 1];
} AKeyRoom;

/* The key of `k` for a lookup that keeps no reference to it: the key of a whole number (an
   Int, a Bool or a whole Float, as `ahs_key_enc` writes them) is written into `room` and
   immortal, so releasing it does nothing and nothing is allocated; any other key is
   `ahs_key_owned`. Never stored in a map: a key that goes in is `ahs_key_owned`. */
/* The room a list key is written into for one lookup (one per thread, see ahs_par_list). */
static AHS_TLS SB ahs_key_enc_room = {NULL, 0, 0};
static AHS_TLS AStr *ahs_key_scratch = NULL;
static AHS_TLS size_t ahs_key_scratch_cap = 0;

static AV ahs_key_borrow(AV k, AKeyRoom *room) {
    int64_t n;
    AStr *s;
    AV v;
    if (k.tag == AT_INT)
        n = k.u.i;
    else if (k.tag == AT_BOOL)
        n = k.u.b ? 1 : 0;
    else if (k.tag == AT_FLOAT && k.u.f == floor(k.u.f) && fabs(k.u.f) < 9.0e18)
        n = (int64_t)k.u.f;
    else if (k.tag == AT_LIST) {
        /* A list key (Python's tuple) is written into one text kept for these lookups: a
           lookup holds its key only until it has searched. */
        SB enc = ahs_key_enc_room;
        AStr *scratch = ahs_key_scratch;
        size_t scratch_cap = ahs_key_scratch_cap;
        AV bad;
        if (!ahs_keyable(k, &bad)) return ahs_key_owned(k);
        enc.len = 0;
        ahs_key_enc(&enc, k);
        if (enc.len > scratch_cap) {
            scratch_cap = enc.len * 2 + 32;
            scratch = (AStr *)ahs_realloc(scratch, sizeof(AStr) + scratch_cap + 1);
        }
        scratch->rc = AHS_IMMORTAL;
        scratch->len = enc.len;
        scratch->chars = 0;
        scratch->marks = NULL;
        scratch->cap = scratch_cap;
        memcpy(scratch->data, enc.p, enc.len);
        scratch->data[enc.len] = 0;
        ahs_key_enc_room = enc;
        ahs_key_scratch = scratch;
        ahs_key_scratch_cap = scratch_cap;
        v.tag = AT_STR;
        v.u.s = scratch;
        return v;
    } else
        return ahs_key_owned(k);
    s = (AStr *)(void *)room->room;
    s->rc = AHS_IMMORTAL;
    s->len = 18;
    s->chars = 0;
    s->marks = NULL;
    s->cap = 18;
    s->data[0] = 0;
    s->data[1] = 'i';
    ahs_hex16(s->data + 2, (uint64_t)n ^ (1ULL << 63));
    s->data[18] = 0;
    v.tag = AT_STR;
    v.u.s = s;
    return v;
}

static uint64_t ahs_key_hex(const char *p, size_t n) {
    uint64_t v = 0;
    size_t k;
    for (k = 0; k < n && k < 16; k++) {
        char c = p[k];
        v = v * 16 + (uint64_t)(c >= 'a' ? c - 'a' + 10 : c - '0');
    }
    return v;
}

/* The value a key stands for: a reference of its own. */
static AV ahs_key_value_n(const char *p, size_t n) {
    if (n == 0 || p[0] != 0) return ahs_str_new(p, n);
    if (n >= 2 && p[1] == 's') return ahs_str_new(p + 2, n - 2);
    if (n >= 2 && p[1] == 'i') return ahs_int((int64_t)(ahs_key_hex(p + 2, n - 2) ^ (1ULL << 63)));
    if (n >= 2 && p[1] == 'f') {
        uint64_t ordered = ahs_key_hex(p + 2, n - 2), bits;
        double f;
        bits = (ordered >> 63) ? (ordered & ~(1ULL << 63)) : ~ordered;
        memcpy(&f, &bits, sizeof f);
        return ahs_float(f);
    }
    if (n >= 2 && p[1] == 'n') return ahs_unit();
    if (n >= 3 && p[1] == 'g') {
        int ok;
        return big_parse(p + 2, n - 2, &ok);
    }
    if (n >= 2 && (p[1] == 'o' || p[1] == 't') && ahs_object_keys_set) {
        AV key = ahs_str_new(p, n);
        size_t pos;
        int found = ahs_map_find(ahs_object_keys.u.m, key.u.s, &pos);
        ahs_release(key);
        if (found) return ahs_retain(ahs_object_keys.u.m->vals[pos]);
    }
    if (n >= 2 && p[1] == 'l') {
        AV out = ahs_list_new(4);
        SB one;
        size_t k = 2;
        sb_init(&one);
        while (k < n) {
            char c = p[k++];
            if (c == 2 && k < n) {
                sb_putc(&one, p[k++]);
            } else if (c == 1) {
                AV text = sb_finish(&one);
                ahs_list_push_move(out, ahs_key_value_n(text.u.s->data, text.u.s->len));
                ahs_release(text);
                sb_init(&one);
            } else {
                sb_putc(&one, c);
            }
        }
        ahs_release(sb_finish(&one));
        out.u.l->tuple = ahs_py_order; /* only a tuple can be a key of Python's */
        return out;
    }
    return ahs_str_new(p, n);
}

static AV ahs_key_value(AV key) {
    if (ahs_key_plain(key.u.s)) return ahs_retain(key);
    return ahs_key_value_n(key.u.s->data, key.u.s->len);
}

/* `Key `a` not found in map`, a key that is no text as its value: `Key 5 not found in map`.
   Takes the key's reference: nothing is left held when the error is caught. */
static void ahs_key_missing(AV key) {
    char text[1024];
    if (ahs_key_plain(key.u.s)) {
        snprintf(text, sizeof text, "Key `%s` not found in map", key.u.s->data);
    } else {
        SB b;
        AV v = ahs_key_value(key), shown;
        sb_init(&b);
        /* Python's `KeyError` shows the key as Python writes it: `None`, `(1, 2)`. */
        if (ahs_py_order) sb_put_py(&b, v, 1);
        else sb_put_value(&b, v, 1);
        ahs_release(v);
        shown = sb_finish(&b);
        snprintf(text, sizeof text, "Key %s not found in map", shown.u.s->data);
        ahs_release(shown);
    }
    ahs_release(key);
    ahs_fail("%s", text);
}

/* `{k: v}` literal entry and `m[k] = v` on a fresh map. */
AHS_FN void ahs_map_insert(AV map, AV key, AV val) {
    AV k = ahs_key_owned(key);
    ahs_map_set(map, k, val);
    ahs_release(k);
}

/* ---------------------------------------------------------------- models */

/* Builds a model from field names/values given in declaration order (values borrowed). */
AHS_FN AV ahs_model_new(const char *name, size_t n, const char **sorted_names,
                        const char **given_names, const AV *given_vals) {
    AV out;
    size_t k, j;
    AModel *d = (AModel *)ahs_alloc(sizeof(AModel));
    d->rc = 1;
    d->name = name;
    d->n = n;
    d->names = sorted_names;
    d->vals = (AV *)ahs_alloc(sizeof(AV) * (n ? n : 1));
    for (k = 0; k < n; k++) {
        d->vals[k] = ahs_unit();
        for (j = 0; j < n; j++)
            if (!strcmp(sorted_names[k], given_names[j])) d->vals[k] = ahs_retain(given_vals[j]);
    }
    out.tag = AT_MODEL;
    out.u.d = d;
    return out;
}

static size_t ahs_field_pos(AV m, const char *field) {
    size_t k;
    if (m.tag != AT_MODEL) ahs_fail("Cannot access field `%s` on %s", field, ahs_type_name(m));
    for (k = 0; k < m.u.d->n; k++)
        if (!strcmp(m.u.d->names[k], field)) return k;
    ahs_fail("Model `%s` has no field `%s`", m.u.d->name, field);
}

/* `m.field`: a model field, a map key, or on a list the field of every element. */
AHS_FN AV ahs_field(AV m, const char *field) {
    if (m.tag == AT_MAP) {
        size_t pos;
        AV key = ahs_str_new(field, strlen(field));
        int found = ahs_map_find(m.u.m, key.u.s, &pos);
        ahs_release(key);
        if (!found) ahs_fail("Key `%s` not found in map", field);
        return ahs_retain(m.u.m->vals[pos]);
    }
    if (m.tag == AT_LIST) {
        size_t k;
        AV out = ahs_list_new(m.u.l->len);
        for (k = 0; k < m.u.l->len; k++) ahs_list_push_move(out, ahs_field(m.u.l->items[k], field));
        return out;
    }
    {
        /* The position first: `ahs_field_pos` stops the program when `m` is not a record. */
        size_t at = ahs_field_pos(m, field);
        return ahs_retain(m.u.d->vals[at]);
    }
}

AHS_FN AV *ahs_place_field(AV *slot, const char *field) {
    size_t pos = ahs_field_pos(*slot, field);
    ahs_own(slot);
    return &slot->u.d->vals[pos];
}

/* ---------------------------------------------------------------- indexing */

static size_t ahs_resolve_index(AV i, size_t len, const char *what) {
    int64_t real;
    if (i.tag == AT_BOOL && ahs_py_order) i = ahs_int(i.u.b);
    if (i.tag != AT_INT) ahs_fail("List index must be an integer, found %s", ahs_type_name(i));
    real = i.u.i < 0 ? (int64_t)len + i.u.i : i.u.i;
    if (real < 0 || real >= (int64_t)len)
        ahs_fail("%s index %lld out of bounds (len=%zu)", what, (long long)i.u.i, len);
    return (size_t)real;
}

static int rx_group_at(AV map, AV index, AV *out);

AHS_FN AV ahs_index(AV t, AV i) {
    size_t pos;
    switch (t.tag) {
    case AT_LIST:
        return ahs_retain(t.u.l->items[ahs_resolve_index(i, t.u.l->len, "List")]);
    case AT_STR: {
        size_t len = ahs_str_chars(t.u.s), off;
        pos = ahs_resolve_index(i, len, "String");
        off = ahs_str_offset(t.u.s, pos);
        return ahs_str_char(t.u.s->data + off, (size_t)utf8_len((unsigned char)t.u.s->data[off]));
    }
    case AT_MAP: {
        AKeyRoom room;
        AV key = ahs_key_borrow(i, &room);
        if (!ahs_map_find(t.u.m, key.u.s, &pos)) {
            /* `m[1]`, `m["name"]` of a match of `re` is its group. */
            AV group;
            if (rx_group_at(t, i, &group)) {
                ahs_release(key);
                return group;
            }
            ahs_key_missing(key);
        }
        ahs_release(key);
        return ahs_retain(t.u.m->vals[pos]);
    }
    default:
        ahs_fail("Cannot index into %s", ahs_type_name(t));
    }
}

/* Pointer to the element `i` of the collection in `*slot`, owning the collection first.
 * With `insert`, a missing map key is added (holding Unit) for the caller to fill. */
AHS_FN AV *ahs_place_index(AV *slot, AV i, bool insert) {
    size_t pos;
    if (slot->tag == AT_LIST) {
        pos = ahs_resolve_index(i, slot->u.l->len, insert && ahs_py_order ? "List assignment" : "List");
        ahs_own(slot);
        return &slot->u.l->items[pos];
    }
    if (slot->tag == AT_MAP) {
        AKeyRoom room;
        AV key = ahs_key_borrow(i, &room);
        ahs_own(slot);
        if (!ahs_map_find(slot->u.m, key.u.s, &pos)) {
            AV owned;
            if (!insert) ahs_key_missing(key);
            /* The key goes into the map: one of its own. */
            owned = ahs_key_owned(i);
            ahs_release(key);
            pos = ahs_map_add_new(slot->u.m, owned, ahs_unit());
            ahs_release(owned);
            return &slot->u.m->vals[pos];
        }
        ahs_release(key);
        return &slot->u.m->vals[pos];
    }
    ahs_fail("Cannot index into %s", ahs_type_name(*slot));
}

/* `d[k] = d.get(k, dflt) + add` (docs/DESIGN_V203.md): a map no other value holds is searched
   once; anything else as written, the `get`, the sum, then the store. */
AHS_FN AV ahs_m_get(AV t, AV key, AV dflt);
static AV ahs_bump_add(AV a, AV b) {
    int64_t r;
    if (a.tag == AT_INT && b.tag == AT_INT && !__builtin_add_overflow(a.u.i, b.u.i, &r))
        return ahs_int(r);
    return ahs_arith('+', a, b);
}
AHS_FN void ahs_map_bump(AV *slot, AV k, AV dflt, AV add) {
    if (slot->tag == AT_MAP && slot->u.m->rc == 1) {
        AMap *m = slot->u.m;
        AKeyRoom room;
        size_t pos;
        AV key = ahs_key_borrow(k, &room);
        if (ahs_map_find(m, key.u.s, &pos)) {
            AV r, old;
            ahs_release(key);
            r = ahs_bump_add(m->vals[pos], add);
            old = m->vals[pos];
            m->vals[pos] = r;
            ahs_release(old);
        } else {
            AV r = ahs_bump_add(dflt, add), owned;
            ahs_release(key);
            owned = ahs_key_owned(k);
            ahs_map_add_new(m, owned, r);
            ahs_release(owned);
            ahs_release(r);
        }
        return;
    }
    {
        AV v = ahs_m_get(*slot, k, dflt);
        AV r = ahs_bump_add(v, add);
        AV *p = ahs_place_index(slot, k, true);
        ahs_store(p, r);
        ahs_release(r);
        ahs_release(v);
    }
}

/* ---------------------------------------------------------------- lent arguments
 *
 * A function that changes a list, map or record it was given changes the caller's value
 * (see effects.rs). Such a parameter is an `AV *`: the caller's own variable, element or
 * field when the function cannot reach it in any other way, else a copy the caller checks
 * and stores when the call returns. These helpers find the caller's place; they answer
 * NULL, and never fail, for a value that is not a place of its own (a character of a
 * String, a missing element). */

AHS_FN AV *ahs_lend_index(AV *slot, AV i) {
    size_t pos;
    if (!slot) return NULL;
    if (slot->tag == AT_LIST) {
        int64_t len = (int64_t)slot->u.l->len, real;
        if (i.tag != AT_INT) return NULL;
        real = i.u.i < 0 ? len + i.u.i : i.u.i;
        if (real < 0 || real >= len) return NULL;
        ahs_own(slot);
        return &slot->u.l->items[real];
    }
    if (slot->tag == AT_MAP) {
        if (i.tag != AT_STR || !ahs_key_plain(i.u.s) || !ahs_map_find(slot->u.m, i.u.s, &pos))
            return NULL;
        ahs_own(slot);
        ahs_map_find(slot->u.m, i.u.s, &pos);
        return &slot->u.m->vals[pos];
    }
    return NULL;
}

AHS_FN AV *ahs_lend_field(AV *slot, const char *field) {
    size_t k;
    if (!slot || slot->tag != AT_MODEL) return NULL;
    for (k = 0; k < slot->u.d->n; k++)
        if (!strcmp(slot->u.d->names[k], field)) {
            ahs_own(slot);
            return &slot->u.d->vals[k];
        }
    return NULL;
}

/* The very same list, map or record (a collection that has a second holder is copied
 * before it is changed, so a kept holder shows whether a change happened). */
static int ahs_same_collection(AV a, AV b) {
    if (a.tag == AT_LIST || a.tag == AT_MAP || a.tag == AT_MODEL)
        return a.tag == b.tag && a.u.rc == b.u.rc;
    return a.tag == b.tag;
}

/* The function changed the copy it was given. */
AHS_FN bool ahs_lend_changed(AV kept, AV back) { return !ahs_same_collection(back, kept); }

/* Stores a changed copy in the caller's place, unless the call changed the place too. */
AHS_FN void ahs_lend_back(AV *place, AV kept, AV back, const char *root, const char *fn) {
    if (!place || !ahs_same_collection(*place, kept))
        ahs_fail("`%s` was changed in two ways during the call of `%s` (through a parameter "
                 "and by its own name, or through two parameters); change it in one way only",
                 root, fn);
    ahs_store(place, back);
}

/* ---------------------------------------------------------------- arithmetic */

/* Stops when `each * count` elements are over the limit, with the count the interpreter
   prints (one that does not fit shows as the largest size). */
static void ahs_check_product(size_t each, size_t count, const char *what) {
    size_t total = (count && each > SIZE_MAX / count) ? SIZE_MAX : each * count;
    if (total > AHS_MAX_BUILT)
        ahs_fail("`%s` would build %zu elements (limit %zu)", what, total, (size_t)AHS_MAX_BUILT);
}

static AV ahs_repeat_str(AStr *s, AV n) {
    SB b = {NULL, 0, 0};
    int64_t k, count;
    if (n.tag != AT_INT) ahs_fail("`repeat` needs an Int count, found %s", ahs_type_name(n));
    count = n.u.i < 0 ? 0 : n.u.i;
    ahs_check_product(utf8_count(s->data, s->len), (size_t)count, "repeat");
    for (k = 0; k < count; k++) sb_put(&b, s->data, s->len);
    return sb_finish(&b);
}

static AV ahs_repeat_list(AList *l, AV n) {
    int64_t k, count;
    size_t j;
    AV out;
    if (n.tag != AT_INT) ahs_fail("`*` needs an Int count, found %s", ahs_type_name(n));
    count = n.u.i < 0 ? 0 : n.u.i;
    ahs_check_product(l->len, (size_t)count, "*");
    out = ahs_list_new(l->len * (size_t)count);
    for (k = 0; k < count; k++)
        for (j = 0; j < l->len; j++) ahs_list_push_move(out, ahs_retain(l->items[j]));
    out.u.l->tuple = l->tuple;
    return out;
}

static double ahs_num(AV v) { return v.tag == AT_INT ? (double)v.u.i : v.u.f; }
static int ahs_is_num(AV v) { return v.tag == AT_INT || v.tag == AT_FLOAT; }

/* Arithmetic with at least one quantity operand (the interpreter's `eval_arith` rules). */
static AV ahs_qty_arith(char op, AV a, AV b) {
    static const int none[7] = {0, 0, 0, 0, 0, 0, 0};
    char opname[2];
    int dim[7], k;
    char label[160];
    opname[0] = op;
    opname[1] = '\0';
    if (op == '+' || op == '-') {
        if (a.tag == AT_QTY && b.tag == AT_QTY) {
            if (!ahs_dim_eq(a.u.q->dim, b.u.q->dim)) ahs_dim_mismatch(a.u.q->dim, b.u.q->dim, opname);
            return ahs_qty(op == '+' ? a.u.q->raw + b.u.q->raw : a.u.q->raw - b.u.q->raw,
                           a.u.q->dim, a.u.q->label);
        }
        if (a.tag == AT_QTY && ahs_is_num(b)) {
            double r = ahs_num(b);
            if (!ahs_dim_scalar(a.u.q->dim)) ahs_dim_mismatch(a.u.q->dim, none, opname);
            return ahs_float(op == '+' ? a.u.q->raw + r : a.u.q->raw - r);
        }
        if (b.tag == AT_QTY && ahs_is_num(a) && !ahs_dim_scalar(b.u.q->dim))
            ahs_dim_mismatch(none, b.u.q->dim, opname);
    } else if (op == '*' || op == '/') {
        if (a.tag == AT_QTY && b.tag == AT_QTY) {
            double raw;
            if (op == '/' && b.u.q->raw == 0.0) ahs_fail("Division by zero");
            for (k = 0; k < 7; k++) {
                dim[k] = op == '*' ? a.u.q->dim[k] + b.u.q->dim[k] : a.u.q->dim[k] - b.u.q->dim[k];
                if (dim[k] < -128 || dim[k] > 127)
                    ahs_fail("Dimension exponent overflow (unit exponents must fit in -128..=127)");
            }
            raw = op == '*' ? a.u.q->raw * b.u.q->raw : a.u.q->raw / b.u.q->raw;
            if (ahs_dim_scalar(dim)) return ahs_float(raw);
            ahs_format_dim(dim, label, sizeof label);
            return ahs_qty(raw, dim, label);
        }
        if (a.tag == AT_QTY && ahs_is_num(b)) {
            if (op == '*') return ahs_qty(a.u.q->raw * ahs_num(b), a.u.q->dim, a.u.q->label);
            if ((b.tag == AT_INT && b.u.i == 0) || (b.tag == AT_FLOAT && b.u.f == 0.0))
                ahs_fail("Division by zero");
            return ahs_qty(a.u.q->raw / ahs_num(b), a.u.q->dim, a.u.q->label);
        }
        if (b.tag == AT_QTY && ahs_is_num(a)) {
            if (op == '*') return ahs_qty(ahs_num(a) * b.u.q->raw, b.u.q->dim, b.u.q->label);
            if (b.u.q->raw == 0.0) ahs_fail("Division by zero");
            for (k = 0; k < 7; k++) {
                dim[k] = -b.u.q->dim[k];
                if (dim[k] > 127)
                    ahs_fail("Dimension exponent overflow (unit exponents must fit in -128..=127)");
            }
            ahs_format_dim(dim, label, sizeof label);
            return ahs_qty(ahs_num(a) / b.u.q->raw, dim, label);
        }
    }
    ahs_fail("Unsupported operands for `%c`: %s and %s", op, ahs_type_name(a), ahs_type_name(b));
}

static AV ahs_py_set_minus(AV a, AV b);

AHS_FN AV ahs_arith(char op, AV a, AV b) {
    int64_t r;
    if (ahs_py_order && (a.tag == AT_BOOL || b.tag == AT_BOOL)) {
        /* To Python a Bool is the number 0 or 1. */
        if (a.tag == AT_BOOL) a = ahs_int(a.u.b);
        if (b.tag == AT_BOOL) b = ahs_int(b.u.b);
        return ahs_arith(op, a, b);
    }
    if (op == '-' && AHS_IS_SET(a) && AHS_IS_SET(b)) return ahs_py_set_minus(a, b);
    if (op == '+' && a.tag == AT_LIST && b.tag == AT_LIST && a.u.l->tuple != b.u.l->tuple)
        ahs_fail("TypeError: can only concatenate %s (not \"%s\") to %s", ahs_kind_name(a),
                 ahs_kind_name(b), ahs_kind_name(a));
    if (op == '*' && a.tag == AT_STR && b.tag == AT_INT) return ahs_repeat_str(a.u.s, b);
    if (op == '*' && a.tag == AT_INT && b.tag == AT_STR) return ahs_repeat_str(b.u.s, a);
    if (op == '*' && a.tag == AT_LIST && b.tag == AT_INT) return ahs_repeat_list(a.u.l, b);
    if (op == '*' && a.tag == AT_INT && b.tag == AT_LIST) return ahs_repeat_list(b.u.l, a);
    if (op == '+' && a.tag == AT_LIST && b.tag == AT_LIST) {
        AV out = ahs_list_copy(a.u.l);
        size_t k;
        if (a.u.l->len + b.u.l->len > AHS_MAX_BUILT)
            ahs_fail("`+` would build %zu elements (limit %zu)", a.u.l->len + b.u.l->len,
                     (size_t)AHS_MAX_BUILT);
        for (k = 0; k < b.u.l->len; k++) ahs_list_push_move(out, ahs_retain(b.u.l->items[k]));
        out.u.l->tuple = a.u.l->tuple;
        return out;
    }
    if ((op == '-' || op == '*' || op == '/' || op == '%') && a.tag == AT_LIST &&
        b.tag == AT_LIST) {
        /* Elementwise: `[1, 2] * [3, 4]` is `[3, 8]`. */
        size_t k, n = a.u.l->len;
        AV out;
        if (b.u.l->len != n) {
            ahs_fail("`%c` on two lists needs equal lengths, found %zu and %zu", op, n,
                     b.u.l->len);
        }
        out = ahs_list_new(n);
        for (k = 0; k < n; k++) ahs_list_push_move(out, ahs_arith(op, a.u.l->items[k], b.u.l->items[k]));
        return out;
    }
    if (op == '+' && a.tag == AT_STR && b.tag == AT_STR) {
        SB s = {NULL, 0, 0};
        sb_put(&s, a.u.s->data, a.u.s->len);
        sb_put(&s, b.u.s->data, b.u.s->len);
        return sb_finish(&s);
    }
    if (a.tag == AT_QTY || b.tag == AT_QTY) return ahs_qty_arith(op, a, b);
    if ((a.tag == AT_BIG && (b.tag == AT_INT || b.tag == AT_BIG || b.tag == AT_FLOAT)) ||
        (b.tag == AT_BIG && (a.tag == AT_INT || a.tag == AT_FLOAT)))
        return ahs_big_arith(op, a, b);
    if (a.tag == AT_INT && b.tag == AT_INT) {
        switch (op) {
        case '+':
            if (__builtin_add_overflow(a.u.i, b.u.i, &r)) {
                if (ahs_py_order) return ahs_big_arith(op, a, b);
                ahs_fail("Integer overflow");
            }
            return ahs_int(r);
        case '-':
            if (__builtin_sub_overflow(a.u.i, b.u.i, &r)) {
                if (ahs_py_order) return ahs_big_arith(op, a, b);
                ahs_fail("Integer overflow");
            }
            return ahs_int(r);
        case '*':
            if (__builtin_mul_overflow(a.u.i, b.u.i, &r)) {
                if (ahs_py_order) return ahs_big_arith(op, a, b);
                ahs_fail("Integer overflow");
            }
            return ahs_int(r);
        case '/':
            if (b.u.i == 0) ahs_fail("Division by zero");
            if (a.u.i == INT64_MIN && b.u.i == -1) {
                if (ahs_py_order) return ahs_big_arith(op, a, b);
                ahs_fail("Integer overflow");
            }
            return ahs_int(a.u.i / b.u.i);
        default:
            if (b.u.i == 0) ahs_fail("Modulo by zero");
            if (a.u.i == INT64_MIN && b.u.i == -1) return ahs_int(0);
            return ahs_int(a.u.i % b.u.i);
        }
    }
    if (ahs_is_num(a) && ahs_is_num(b)) {
        double l = ahs_num(a), rr = ahs_num(b);
        switch (op) {
        case '+':
            return ahs_float(l + rr);
        case '-':
            return ahs_float(l - rr);
        case '*':
            return ahs_float(l * rr);
        case '/':
            if (rr == 0.0)
                ahs_fail(ahs_py_order && a.tag == AT_FLOAT ? "ZeroDivisionError: float division by zero"
                                                           : "Division by zero");
            return ahs_float(l / rr);
        default:
            if (rr == 0.0)
                ahs_fail(ahs_py_order ? "ZeroDivisionError: float modulo by zero" : "Modulo by zero");
            return ahs_float(fmod(l, rr));
        }
    }
    /* `fmt % args` of a Python program, the format held in a name. */
    if (op == '%' && a.tag == AT_STR && ahs_py_order) return ahs_py_percent(a, b);
    ahs_fail("Cannot apply `%c` to %s and %s", op, ahs_type_name(a), ahs_type_name(b));
}

AHS_FN AV ahs_neg(AV v) {
    if (v.tag == AT_BIG || (ahs_py_order && v.tag == AT_INT && v.u.i == INT64_MIN))
        return big_addsub(ahs_int(0), v, 1);
    if (v.tag == AT_INT) {
        if (v.u.i == INT64_MIN) ahs_fail("Integer overflow on negation");
        return ahs_int(-v.u.i);
    }
    if (v.tag == AT_FLOAT) return ahs_float(-v.u.f);
    if (v.tag == AT_BOOL && ahs_py_order) return ahs_int(-(int64_t)v.u.b);
    if (v.tag == AT_QTY) return ahs_qty(-v.u.q->raw, v.u.q->dim, v.u.q->label);
    ahs_fail("Cannot negate value %s", ahs_type_name(v));
}

AHS_FN AV ahs_not(AV v) {
    if (!ahs_has_truth(v)) ahs_fail("Cannot apply logical `not` to %s", ahs_type_name(v));
    return ahs_bool(!ahs_truth(v));
}

/* ---------------------------------------------------------------- iteration */

/* The values a `for` loop visits (owned list): list elements, characters, map keys. */
AHS_FN AV ahs_iter(AV v) {
    size_t k;
    AV out;
    switch (v.tag) {
    case AT_LIST:
        return ahs_retain(v);
    case AT_STR:
        out = ahs_list_new(v.u.s->len);
        for (k = 0; k < v.u.s->len;) {
            size_t n = (size_t)utf8_len((unsigned char)v.u.s->data[k]);
            ahs_list_push_move(out, ahs_str_char(v.u.s->data + k, n));
            k += n;
        }
        return out;
    case AT_MAP:
        ahs_map_sort(v.u.m);
        out = ahs_list_new(v.u.m->len);
        for (k = 0; k < v.u.m->len; k++) ahs_list_push_move(out, ahs_key_value(v.u.m->keys[k]));
        return out;
    default:
        ahs_fail("Cannot iterate over a %s value", ahs_type_name(v));
    }
}

AHS_FN int64_t ahs_range_bound(AV v) {
    if (v.tag != AT_INT) ahs_fail("Range bounds must be integers, found %s", ahs_type_name(v));
    return v.u.i;
}

AHS_FN AV ahs_range(AV a, AV b) {
    int64_t s = ahs_range_bound(a), e = ahs_range_bound(b), k;
    AV out;
    if (e > s && (uint64_t)(e - s) > AHS_MAX_BUILT)
        ahs_fail("Range size exceeds limit (%zu)", AHS_MAX_BUILT);
    out = ahs_list_new(e > s ? (size_t)(e - s) : 0);
    for (k = s; k < e; k++) ahs_list_push_move(out, ahs_int(k));
    return out;
}

/* ---------------------------------------------------------------- functions */

static AV ahs_render_join(AList *l, const char *sep, size_t seplen) {
    SB b = {NULL, 0, 0};
    size_t k;
    for (k = 0; k < l->len; k++) {
        if (k) sb_put(&b, sep, seplen);
        sb_put_value(&b, l->items[k], 0);
        /* The interpreter's limit and words (`render_join`): bytes, asked after every item. */
        if (b.len > AHS_MAX_BUILT) {
            size_t n = b.len;
            free(b.p);
            ahs_fail("`join` would build %zu elements (limit %zu)", n, AHS_MAX_BUILT);
        }
    }
    return sb_finish(&b);
}

static AList *ahs_need_list(AV v, const char *what) {
    if (v.tag != AT_LIST) ahs_fail("`%s` expects a List, found %s", what, ahs_type_name(v));
    return v.u.l;
}

static AStr *ahs_need_str(AV v, const char *what) {
    if (v.tag != AT_STR) {
        if (strncmp(what, "Str.", 4) == 0)
            ahs_fail("Expected string argument in `%s`, found %s", what, ahs_type_name(v));
        ahs_fail("`%s` expects a String argument, found %s", what, ahs_type_name(v));
    }
    return v.u.s;
}

AHS_FN AV ahs_f_len(AV v) {
    switch (v.tag) {
    case AT_LIST:
        return ahs_int((int64_t)v.u.l->len);
    case AT_STR:
        return ahs_int((int64_t)ahs_str_chars(v.u.s));
    case AT_MAP:
        return ahs_int((int64_t)v.u.m->len);
    default:
        ahs_fail("`len` of a %s value", ahs_type_name(v));
    }
}

AHS_FN AV ahs_f_sum(AV v) {
    AList *l;
    AV total = ahs_int(0), next;
    size_t k;
    if (ahs_py_order && v.tag == AT_MAP) {
        AV keys = ahs_iter(v);
        total = ahs_f_sum(keys);
        ahs_release(keys);
        return total;
    }
    l = ahs_need_list(v, "sum");
    if (ahs_py_order) {
        /* Python 3.12's sum: whole numbers exactly until the first Float, then Neumaier's
           compensation (`python_float_sum` in stdlib.rs). */
        int64_t whole = 0;
        size_t at = 0;
        int plain = 1;
        for (; at < l->len; at++) {
            AV x = l->items[at];
            if (x.tag == AT_INT) {
                if (__builtin_add_overflow(whole, x.u.i, &whole)) { plain = 0; break; }
            } else if (x.tag == AT_BOOL) whole += x.u.b ? 1 : 0;
            else break;
        }
        if (plain && at < l->len && l->items[at].tag == AT_FLOAT) {
            double f = (double)whole, c = 0.0;
            for (k = at; k < l->len; k++) {
                AV x = l->items[k];
                double y, t;
                if (x.tag == AT_FLOAT) y = x.u.f;
                else if (x.tag == AT_INT && (x.u.i <= (1LL << 53) && x.u.i >= -(1LL << 53))) y = (double)x.u.i;
                else if (x.tag == AT_BOOL) y = x.u.b ? 1.0 : 0.0;
                else { plain = 0; break; }
                t = f + y;
                if (fabs(f) >= fabs(y)) c += (f - t) + y;
                else c += (y - t) + f;
                f = t;
            }
            if (plain) {
                if (c != 0.0 && isfinite(c)) f += c;
                return ahs_float(f);
            }
        }
    }
    for (k = 0; k < l->len; k++) {
        next = ahs_arith('+', total, l->items[k]);
        ahs_release(total);
        total = next;
    }
    return total;
}

AHS_FN AV ahs_f_sorted(AV v) {
    AV items = ahs_iter(v), out;
    AV *tmp;
    ahs_check_orderable(items.u.l->items, items.u.l->len, "sorted");
    out = ahs_list_copy(items.u.l);
    ahs_release(items);
    tmp = (AV *)ahs_alloc(sizeof(AV) * (out.u.l->len ? out.u.l->len : 1));
    ahs_sort_items(out.u.l->items, tmp, out.u.l->len);
    free(tmp);
    return out;
}

/* `xs by key`: `[key, element]` pairs in, the elements out in the order of their keys. */
AHS_FN AV ahs_f_by(AV v) {
    AV pairs = ahs_iter(v), sorted, out;
    AV *keys, *tmp;
    size_t k, n = pairs.u.l->len;
    keys = (AV *)ahs_alloc(sizeof(AV) * (n ? n : 1));
    for (k = 0; k < n; k++) {
        AV pair = pairs.u.l->items[k];
        if (pair.tag != AT_LIST || pair.u.l->len != 2) {
            free(keys);
            ahs_fail("`by` expects [key, element] pairs");
        }
        keys[k] = pair.u.l->items[0];
    }
    if (n && (ahs_rank(keys[0]) < 0)) {
        AV first = keys[0];
        free(keys);
        ahs_fail("`by` cannot order %s and %s values", ahs_type_name(first), ahs_type_name(first));
    }
    for (k = 0; k < n; k++) {
        if (ahs_rank(keys[k]) != ahs_rank(keys[0]) || ahs_unorderable(keys[k]) ||
            (keys[0].tag == AT_QTY && !ahs_dim_eq(keys[0].u.q->dim, keys[k].u.q->dim))) {
            AV first = keys[0], bad = keys[k];
            free(keys);
            ahs_fail("`by` cannot order %s and %s values", ahs_type_name(first), ahs_type_name(bad));
        }
    }
    free(keys);
    sorted = ahs_list_copy(pairs.u.l);
    tmp = (AV *)ahs_alloc(sizeof(AV) * (n ? n : 1));
    ahs_merge_sort(sorted.u.l->items, tmp, n, 1);
    free(tmp);
    out = ahs_list_new(n);
    for (k = 0; k < n; k++) out.u.l->items[k] = ahs_retain(sorted.u.l->items[k].u.l->items[1]);
    out.u.l->len = n;
    ahs_release(sorted);
    ahs_release(pairs);
    return out;
}

/* `__maxby(pairs)`, `__minby(pairs)` (stdlib.rs): the element of the first pair with the
   largest or the smallest key, in one pass, after the checks `ahs_f_by` makes. */
static AV ahs_best_by(AV v, int want_min) {
    AV pairs = ahs_iter(v), out;
    size_t k, best = 0, n = pairs.u.l->len;
    for (k = 0; k < n; k++) {
        AV pair = pairs.u.l->items[k];
        if (pair.tag != AT_LIST || pair.u.l->len != 2) {
            ahs_release(pairs);
            ahs_fail("`by` expects [key, element] pairs");
        }
    }
    for (k = 0; k < n; k++) {
        AV first = pairs.u.l->items[0].u.l->items[0], key = pairs.u.l->items[k].u.l->items[0];
        if (ahs_rank(first) < 0 || ahs_rank(key) != ahs_rank(first) || ahs_unorderable(key) ||
            (first.tag == AT_QTY && !ahs_dim_eq(first.u.q->dim, key.u.q->dim))) {
            const char *a = ahs_type_name(first), *b = ahs_type_name(ahs_rank(first) < 0 ? first : key);
            ahs_release(pairs);
            ahs_fail("`by` cannot order %s and %s values", a, b);
        }
    }
    if (n == 0) {
        ahs_release(pairs);
        ahs_fail("`%s` of an empty list", want_min ? "min" : "max");
    }
    for (k = 1; k < n; k++) {
        int c = ahs_total_order(pairs.u.l->items[k].u.l->items[0], pairs.u.l->items[best].u.l->items[0]);
        if (want_min ? c < 0 : c > 0) best = k;
    }
    out = ahs_retain(pairs.u.l->items[best].u.l->items[1]);
    ahs_release(pairs);
    return out;
}
/* The same three on a flat list: for each pair its key and then its element, `w == 0`, or
   with a key written as a tuple of `w` items, those items and then the element; no list is
   made for a pair or for such a key (docs/DESIGN_V190.md). A key of `w` items orders as the
   tuple of them would. */
static AV ahs_row_tuple(const AV *items, size_t w) {
    AV t = ahs_list_new(w);
    size_t i;
    for (i = 0; i < w; i++) ahs_list_push_move(t, ahs_retain(items[i]));
    t.u.l->tuple = 1;
    return t;
}
static void ahs_rows_check(const AV *a, size_t n, size_t w) {
    size_t k, i, step = w ? w + 1 : 2;
    if (w) { /* a tuple orders against a tuple: only a value that orders nothing stops it */
        for (k = 0; k < n; k++)
            for (i = 0; i < w; i++)
                if (ahs_unorderable(a[step * k + i])) {
                    AV first = ahs_row_tuple(a, w), bad = ahs_row_tuple(a + step * k, w);
                    ahs_fail("`by` cannot order %s and %s values", ahs_type_name(first), ahs_type_name(bad));
                }
        return;
    }
    if (n && ahs_rank(a[0]) < 0)
        ahs_fail("`by` cannot order %s and %s values", ahs_type_name(a[0]), ahs_type_name(a[0]));
    for (k = 0; k < n; k++) {
        AV key = a[2 * k];
        if (ahs_rank(key) != ahs_rank(a[0]) || ahs_unorderable(key) ||
            (a[0].tag == AT_QTY && !ahs_dim_eq(a[0].u.q->dim, key.u.q->dim)))
            ahs_fail("`by` cannot order %s and %s values", ahs_type_name(a[0]), ahs_type_name(key));
    }
}
static int ahs_row_order(const AV *x, const AV *y, size_t w) {
    size_t i;
    if (!w) return ahs_total_order(*x, *y);
    for (i = 0; i < w; i++) {
        int c = ahs_total_order(x[i], y[i]);
        if (c) return c;
    }
    return 0;
}
typedef struct {
    int64_t key;
    size_t at;
} AhsIntKey;
static void ahs_sort_int_keys(AhsIntKey *a, AhsIntKey *tmp, size_t n) {
    size_t mid, i, j, k;
    if (n < 2) return;
    if (n <= 16) { /* insertion: stable, and quick on short runs */
        for (i = 1; i < n; i++) {
            AhsIntKey x = a[i];
            for (j = i; j > 0 && a[j - 1].key > x.key; j--) a[j] = a[j - 1];
            a[j] = x;
        }
        return;
    }
    mid = n / 2;
    ahs_sort_int_keys(a, tmp, mid);
    ahs_sort_int_keys(a + mid, tmp, n - mid);
    if (a[mid - 1].key <= a[mid].key) return;
    i = 0;
    j = mid;
    k = 0;
    while (i < mid && j < n) tmp[k++] = a[j].key < a[i].key ? a[j++] : a[i++];
    while (i < mid) tmp[k++] = a[i++];
    while (j < n) tmp[k++] = a[j++];
    memcpy(a, tmp, sizeof(AhsIntKey) * n);
}
/* Keys that are all tuples (or lists) of the same few whole numbers: compared as rows of
   int64_t, in the order `ahs_total_order` gives them. */
#define AHS_ROW_KEYS 4
typedef struct {
    int64_t key[AHS_ROW_KEYS];
    size_t at;
} AhsRowKey;
static int ahs_row_less(const AhsRowKey *a, const AhsRowKey *b, size_t w) {
    size_t i;
    for (i = 0; i < w; i++)
        if (a->key[i] != b->key[i]) return a->key[i] < b->key[i];
    return 0;
}
static void ahs_sort_row_keys(AhsRowKey *a, AhsRowKey *tmp, size_t n, size_t w) {
    size_t mid, i, j, k;
    if (n < 2) return;
    if (n <= 16) {
        for (i = 1; i < n; i++) {
            AhsRowKey x = a[i];
            for (j = i; j > 0 && ahs_row_less(&x, &a[j - 1], w); j--) a[j] = a[j - 1];
            a[j] = x;
        }
        return;
    }
    mid = n / 2;
    ahs_sort_row_keys(a, tmp, mid, w);
    ahs_sort_row_keys(a + mid, tmp, n - mid, w);
    if (!ahs_row_less(&a[mid], &a[mid - 1], w)) return;
    i = 0;
    j = mid;
    k = 0;
    while (i < mid && j < n) tmp[k++] = ahs_row_less(&a[j], &a[i], w) ? a[j++] : a[i++];
    while (i < mid) tmp[k++] = a[i++];
    while (j < n) tmp[k++] = a[j++];
    memcpy(a, tmp, sizeof(AhsRowKey) * n);
}
/* Whole-number keys, `w` items of a row or the items of list keys (`w == 0`), as rows of
   int64_t; 0 when some key is not that. */
static size_t ahs_int_row_width(const AV *a, size_t n, size_t w) {
    size_t k, i, step = w ? w + 1 : 2;
    if (!n) return 0;
    if (!w) {
        if (a[0].tag != AT_LIST) return 0;
        w = a[0].u.l->len;
        if (w == 0 || w > AHS_ROW_KEYS) return 0;
        for (k = 0; k < n; k++) {
            AV key = a[2 * k];
            if (key.tag != AT_LIST || key.u.l->len != w) return 0;
            for (i = 0; i < w; i++)
                if (key.u.l->items[i].tag != AT_INT) return 0;
        }
        return w;
    }
    if (w > AHS_ROW_KEYS) return 0;
    for (k = 0; k < n; k++)
        for (i = 0; i < w; i++)
            if (a[step * k + i].tag != AT_INT) return 0;
    return w;
}
static void ahs_sort_rows_at(const AV *a, size_t step, size_t w, size_t *at, size_t *tmp, size_t n) {
    size_t mid, i, j, k;
    if (n < 2) return;
    mid = n / 2;
    ahs_sort_rows_at(a, step, w, at, tmp, mid);
    ahs_sort_rows_at(a, step, w, at + mid, tmp, n - mid);
    i = 0;
    j = mid;
    k = 0;
    while (i < mid && j < n)
        tmp[k++] = ahs_row_order(a + step * at[j], a + step * at[i], w) < 0 ? at[j++] : at[i++];
    while (i < mid) tmp[k++] = at[i++];
    while (j < n) tmp[k++] = at[j++];
    memcpy(at, tmp, sizeof(size_t) * n);
}
AHS_FN AV ahs_by_rows(AV flat, size_t w) {
    size_t k, i, step = w ? w + 1 : 2, n = flat.u.l->len / step, rw;
    const AV *a = flat.u.l->items;
    AV out;
    int ints = !w;
    ahs_rows_check(a, n, w);
    for (k = 0; k < n && ints; k++) ints = a[2 * k].tag == AT_INT;
    rw = ints ? 0 : ahs_int_row_width(a, n, w);
    out = ahs_list_new(n);
    if (rw) {
        AhsRowKey *keys = (AhsRowKey *)ahs_alloc(sizeof(AhsRowKey) * 2 * n);
        for (k = 0; k < n; k++) {
            const AV *row = w ? a + step * k : a[2 * k].u.l->items;
            for (i = 0; i < rw; i++) keys[k].key[i] = row[i].u.i;
            keys[k].at = k;
        }
        ahs_sort_row_keys(keys, keys + n, n, rw);
        for (k = 0; k < n; k++) out.u.l->items[k] = ahs_retain(a[step * keys[k].at + step - 1]);
        free(keys);
    } else if (ints) {
        AhsIntKey *keys = (AhsIntKey *)ahs_alloc(sizeof(AhsIntKey) * (n ? 2 * n : 1));
        for (k = 0; k < n; k++) {
            keys[k].key = a[2 * k].u.i;
            keys[k].at = k;
        }
        ahs_sort_int_keys(keys, keys + n, n);
        for (k = 0; k < n; k++) out.u.l->items[k] = ahs_retain(a[2 * keys[k].at + 1]);
        free(keys);
    } else {
        size_t *at = (size_t *)ahs_alloc(sizeof(size_t) * (n ? 2 * n : 1));
        for (k = 0; k < n; k++) at[k] = k;
        ahs_sort_rows_at(a, step, w, at, at + n, n);
        for (k = 0; k < n; k++) out.u.l->items[k] = ahs_retain(a[step * at[k] + step - 1]);
        free(at);
    }
    out.u.l->len = n;
    return out;
}
AHS_FN AV ahs_best_by_rows(AV flat, size_t w, int want_min) {
    size_t k, best = 0, step = w ? w + 1 : 2, n = flat.u.l->len / step;
    const AV *a = flat.u.l->items;
    ahs_rows_check(a, n, w);
    if (n == 0) ahs_fail("`%s` of an empty list", want_min ? "min" : "max");
    for (k = 1; k < n; k++) {
        int c = ahs_row_order(a + step * k, a + step * best, w);
        if (want_min ? c < 0 : c > 0) best = k;
    }
    return ahs_retain(a[step * best + step - 1]);
}
AHS_FN AV ahs_f___maxby(AV v) { return ahs_best_by(v, 0); }
AHS_FN AV ahs_f___minby(AV v) { return ahs_best_by(v, 1); }

AHS_FN AV ahs_f_reversed(AV v) {
    size_t k;
    AV out;
    if (v.tag == AT_LIST) {
        out = ahs_list_new(v.u.l->len);
        for (k = v.u.l->len; k > 0; k--) ahs_list_push_move(out, ahs_retain(v.u.l->items[k - 1]));
        out.u.l->tuple = v.u.l->tuple; /* `t[::-1]` */
        return out;
    }
    if (v.tag == AT_STR) {
        SB b = {NULL, 0, 0};
        size_t end = v.u.s->len;
        while (end > 0) {
            size_t start = end - 1;
            while (start > 0 && ((unsigned char)v.u.s->data[start] & 0xC0) == 0x80) start--;
            sb_put(&b, v.u.s->data + start, end - start);
            end = start;
        }
        return sb_finish(&b);
    }
    ahs_fail("`reversed` expects a List or String, found %s", ahs_type_name(v));
}

static void ahs_trim_bounds(const char *p, size_t n, size_t *s, size_t *e) {
    int cl;
    *s = 0;
    *e = n;
    while (*s < n && ahs_is_ws(utf8_decode(p + *s, &cl))) *s += (size_t)cl;
    while (*e > *s) {
        size_t st = *e - 1;
        while (st > *s && ((unsigned char)p[st] & 0xC0) == 0x80) st--;
        if (!ahs_is_ws(utf8_decode(p + st, &cl))) break;
        *e = st;
    }
}

AHS_FN AV ahs_f_int(AV v) {
    switch (v.tag) {
    case AT_INT:
        return v;
    case AT_BIG:
        return ahs_retain(v);
    case AT_BOOL:
        return ahs_int(v.u.b ? 1 : 0);
    case AT_FLOAT: {
        double t = trunc(v.u.f);
        if (ahs_py_order && isfinite(t)) return big_from_double(t);
        if (!isfinite(t) || t < -9223372036854775808.0 || t >= 9223372036854775808.0) {
            /* The interpreter names the number, written as `print` writes it. */
            SB b = {NULL, 0, 0};
            sb_puts(&b, "Cannot convert ");
            sb_put_float(&b, v.u.f);
            sb_puts(&b, " to Int");
            ahs_fail_msg(b.p, b.len);
        }
        return ahs_int((int64_t)t);
    }
    case AT_STR: {
        size_t s, e, k;
        uint64_t acc = 0;
        int neg = 0;
        ahs_trim_bounds(v.u.s->data, v.u.s->len, &s, &e);
        k = s;
        if (k < e && (v.u.s->data[k] == '+' || v.u.s->data[k] == '-')) neg = v.u.s->data[k++] == '-';
        if (k >= e) ahs_fail("Cannot convert \"%s\" to Int", v.u.s->data);
        for (; k < e; k++) {
            char c = v.u.s->data[k];
            if (c < '0' || c > '9') ahs_fail("Cannot convert \"%s\" to Int", v.u.s->data);
            if (acc > (UINT64_MAX - 9) / 10) {
                size_t j, from = s + (v.u.s->data[s] == '+' || v.u.s->data[s] == '-');
                if (!ahs_py_order) ahs_fail("Cannot convert \"%s\" to Int", v.u.s->data);
                for (j = k; j < e; j++)
                    if (v.u.s->data[j] < '0' || v.u.s->data[j] > '9')
                        ahs_fail("Cannot convert \"%s\" to Int", v.u.s->data);
                return big_from_digits(v.u.s->data + from, e - from, 10, neg);
            }
            acc = acc * 10 + (uint64_t)(c - '0');
        }
        if (ahs_py_order && acc > (uint64_t)INT64_MAX) {
            size_t from = s + (v.u.s->data[s] == '+' || v.u.s->data[s] == '-');
            return big_from_digits(v.u.s->data + from, e - from, 10, neg);
        }
        if (neg) {
            if (acc > (uint64_t)INT64_MAX + 1) ahs_fail("Cannot convert \"%s\" to Int", v.u.s->data);
            return ahs_int(acc == (uint64_t)INT64_MAX + 1 ? INT64_MIN : -(int64_t)acc);
        }
        if (acc > (uint64_t)INT64_MAX) ahs_fail("Cannot convert \"%s\" to Int", v.u.s->data);
        return ahs_int((int64_t)acc);
    }
    default:
        ahs_fail("Cannot convert a %s value to Int", ahs_type_name(v));
    }
}

/* Rust's `f64::from_str` grammar for finite numbers: [+-] (digits [. digits] | . digits)
   [(e|E) [+-] digits]. The whole length-delimited text must match (embedded NUL rejected). */
static int ahs_float_syntax(const char *p, size_t n) {
    size_t k = 0, whole = 0, frac = 0, exp = 0;
    if (k < n && (p[k] == '+' || p[k] == '-')) k++;
    while (k < n && p[k] >= '0' && p[k] <= '9') k++, whole++;
    if (k < n && p[k] == '.') {
        k++;
        while (k < n && p[k] >= '0' && p[k] <= '9') k++, frac++;
    }
    if (whole + frac == 0) return 0;
    if (k < n && (p[k] == 'e' || p[k] == 'E')) {
        k++;
        if (k < n && (p[k] == '+' || p[k] == '-')) k++;
        while (k < n && p[k] >= '0' && p[k] <= '9') k++, exp++;
        if (!exp) return 0;
    }
    return k == n;
}

/* `inf`, `infinity` and `nan`, in any case and with a sign, as Python's float() reads them. */
static int ahs_endless_word(const char *p, size_t n, double *out) {
    double sign = 1.0;
    char w[9];
    size_t k = 0, i;
    if (n && (p[0] == '+' || p[0] == '-')) {
        sign = p[0] == '-' ? -1.0 : 1.0;
        k = 1;
    }
    if (n - k > 8 || n == k) return 0;
    for (i = 0; k + i < n; i++) w[i] = (char)(p[k + i] >= 'A' && p[k + i] <= 'Z' ? p[k + i] + 32 : p[k + i]);
    w[i] = '\0';
    if (!strcmp(w, "inf") || !strcmp(w, "infinity")) {
        *out = sign * INFINITY;
        return 1;
    }
    if (!strcmp(w, "nan")) {
        *out = NAN;
        return 1;
    }
    return 0;
}

AHS_FN AV ahs_f_float(AV v) {
    switch (v.tag) {
    case AT_INT:
        return ahs_float((double)v.u.i);
    case AT_BIG:
        return ahs_float(big_to_double(v.u.g));
    case AT_FLOAT:
        return v;
    case AT_STR: {
        size_t s, e;
        char *buf, *end = NULL;
        double f;
        ahs_trim_bounds(v.u.s->data, v.u.s->len, &s, &e);
        buf = (char *)ahs_alloc(e - s + 1);
        memcpy(buf, v.u.s->data + s, e - s);
        buf[e - s] = '\0';
        f = ahs_float_syntax(buf, e - s) ? strtod(buf, &end) : 0.0;
        if (ahs_py_order && ahs_endless_word(buf, e - s, &f)) {
            free(buf);
            return ahs_float(f);
        }
        if (!ahs_float_syntax(buf, e - s) || end != buf + (e - s) || (!isfinite(f) && !ahs_py_order)) {
            free(buf);
            ahs_fail("Cannot convert \"%s\" to Float", v.u.s->data);
        }
        free(buf);
        return ahs_float(f);
    }
    case AT_BOOL:
        return ahs_float(v.u.b ? 1.0 : 0.0);
    default:
        ahs_fail("Cannot convert a %s value to Float", ahs_type_name(v));
    }
}

AHS_FN AV ahs_f_str(AV v) { return ahs_to_str(v); }

static uint64_t ahs_gcd_u64(uint64_t a, uint64_t b) {
    while (b) {
        uint64_t t = a % b;
        a = b;
        b = t;
    }
    return a;
}

static uint64_t ahs_uabs(int64_t v) { return v < 0 ? (uint64_t)0 - (uint64_t)v : (uint64_t)v; }

AHS_FN AV ahs_f_gcd_lcm(AV a, AV b, int is_lcm) {
    uint64_t g, r;
    const char *name = is_lcm ? "lcm" : "gcd";
    if (a.tag != AT_INT || b.tag != AT_INT) ahs_fail("`%s` expects two Int arguments", name);
    g = ahs_gcd_u64(ahs_uabs(a.u.i), ahs_uabs(b.u.i));
    if (!is_lcm) {
        r = g;
    } else if (g == 0) {
        r = 0;
    } else if (__builtin_mul_overflow(ahs_uabs(a.u.i) / g, ahs_uabs(b.u.i), &r)) {
        ahs_fail("`lcm` overflowed Int");
    }
    if (r > (uint64_t)INT64_MAX) ahs_fail("`%s` overflowed Int", name);
    return ahs_int((int64_t)r);
}

/* `a * b % n` for `a`, `b` below `n` (at most 2^63): one product when it fits in 64 bits,
   else by doubling, which never passes 2^64. */
static uint64_t ahs_mulmod(uint64_t a, uint64_t b, uint64_t n) {
    uint64_t r = 0;
    if (a < 4294967296ULL && b < 4294967296ULL) return a * b % n;
    while (b) {
        if (b & 1) {
            r += a;
            if (r >= n) r -= n;
        }
        a += a;
        if (a >= n) a -= n;
        b >>= 1;
    }
    return r;
}

/* `pow(base, exponent, modulus)` (stdlib.rs `power_mod`): exact for every Int, a negative
   exponent takes the inverse, the result has the sign of the modulus. */
AHS_FN AV ahs_f___py_mod(AV a, AV b);
/* `pow(b, e, m)` where a side is past 64 bits and `e` is not negative. */
static AV big_pow_mod(AV base, AV exponent, AV modulus) {
    AV acc = ahs_int(1), sq, t;
    int64_t e;
#define AHS_WHOLE_ARG(v) ((v).tag == AT_INT || (v).tag == AT_BIG || (v).tag == AT_BOOL)
    if (!AHS_WHOLE_ARG(base) || !AHS_WHOLE_ARG(exponent) || !AHS_WHOLE_ARG(modulus))
        ahs_fail("TypeError: pow() 3rd argument not allowed unless all arguments are integers");
#undef AHS_WHOLE_ARG
    if (base.tag == AT_BOOL) base = ahs_int(base.u.b);
    if (modulus.tag == AT_BOOL) modulus = ahs_int(modulus.u.b);
    if (exponent.tag == AT_BOOL) exponent = ahs_int(exponent.u.b);
    if (ahs_whole_sign(modulus) == 0) ahs_fail("ValueError: pow() 3rd argument cannot be 0");
    if (exponent.tag != AT_INT || exponent.u.i < 0)
        ahs_fail("ValueError: pow() exponent too large or negative for a number past 64 bits");
    e = exponent.u.i;
    sq = ahs_f___py_mod(base, modulus);
    while (e > 0) {
        if (e & 1) {
            t = ahs_big_arith('*', acc, sq);
            ahs_release(acc);
            acc = ahs_f___py_mod(t, modulus);
            ahs_release(t);
        }
        e >>= 1;
        if (e > 0) {
            t = ahs_big_arith('*', sq, sq);
            ahs_release(sq);
            sq = ahs_f___py_mod(t, modulus);
            ahs_release(t);
        }
    }
    ahs_release(sq);
    t = ahs_f___py_mod(acc, modulus);
    ahs_release(acc);
    return t;
}
AHS_FN AV ahs_f_pow_mod(AV base, AV exponent, AV modulus) {
    int64_t b, e, m;
    uint64_t n, x, r, k;
    if (base.tag == AT_BIG || exponent.tag == AT_BIG || modulus.tag == AT_BIG)
        return big_pow_mod(base, exponent, modulus);
#define AHS_WHOLE(v, out) \
    if ((v).tag == AT_INT) out = (v).u.i; \
    else if ((v).tag == AT_BOOL) out = (v).u.b ? 1 : 0; \
    else ahs_fail("TypeError: pow() 3rd argument not allowed unless all arguments are integers");
    AHS_WHOLE(base, b)
    AHS_WHOLE(exponent, e)
    AHS_WHOLE(modulus, m)
#undef AHS_WHOLE
    if (m == 0) ahs_fail("ValueError: pow() 3rd argument cannot be 0");
    n = m < 0 ? (uint64_t)0 - (uint64_t)m : (uint64_t)m;
    x = b < 0 ? (n - ((uint64_t)0 - (uint64_t)b) % n) % n : (uint64_t)b % n;
    if (e < 0) {
        /* the inverse of x modulo n, by Euclid's steps (every value stays within n) */
        int64_t r0, r1, s0 = 0, s1 = 1, q, t;
        if (n > (uint64_t)INT64_MAX) {
            /* n is 2^63: only odd numbers have an inverse, worked out in unsigned steps */
            uint64_t y = x, inv = 1;
            int i;
            if (!(x & 1)) ahs_fail("ValueError: base is not invertible for the given modulus");
            for (i = 0; i < 6; i++) inv *= 2 - y * inv;
            x = inv & (n - 1);
        } else {
            r0 = (int64_t)n;
            r1 = (int64_t)x;
            while (r1 != 0) {
                q = r0 / r1;
                t = r0 - q * r1;
                r0 = r1;
                r1 = t;
                t = s0 - q * s1;
                s0 = s1;
                s1 = t;
            }
            if (r0 != 1) ahs_fail("ValueError: base is not invertible for the given modulus");
            s0 %= (int64_t)n;
            if (s0 < 0) s0 += (int64_t)n;
            x = (uint64_t)s0;
        }
    }
    k = e < 0 ? (uint64_t)0 - (uint64_t)e : (uint64_t)e;
    r = 1 % n;
    while (k) {
        if (k & 1) r = ahs_mulmod(r, x, n);
        x = ahs_mulmod(x, x, n);
        k >>= 1;
    }
    if (m < 0 && r != 0) return ahs_int((int64_t)(r - n));
    return ahs_int((int64_t)r);
}

/* `round` (mode 0), `floor` (1) and `ceil` (2): the nearest whole number as an Int. */
AHS_FN AV ahs_f_whole(AV v, int mode) {
    const char *name = mode == 0 ? "round" : mode == 1 ? "floor" : "ceil";
    double whole;
    if (v.tag == AT_INT) return v;
    if (v.tag == AT_BIG) return ahs_retain(v);
    if (mode == 0 && ahs_py_order) {
        /* Python's `round(x)`: a half goes to the even neighbour (stdlib.rs `python_round`) */
        if (v.tag == AT_BOOL) return ahs_int(v.u.b ? 1 : 0);
        if (v.tag != AT_FLOAT)
            ahs_fail("TypeError: type %s doesn't define __round__ method", ahs_kind_name(v));
        if (isnan(v.u.f)) ahs_fail("ValueError: cannot convert float NaN to integer");
        if (isinf(v.u.f)) ahs_fail("OverflowError: cannot convert float infinity to integer");
        whole = nearbyint(v.u.f);
        if (whole < -9223372036854775808.0 || whole >= 9223372036854775807.0)
            ahs_fail("`round` result does not fit in Int");
        return ahs_int((int64_t)whole);
    }
    if (v.tag != AT_FLOAT) ahs_fail("`%s` expects a number, found %s", name, ahs_type_name(v));
    whole = mode == 0 ? round(v.u.f) : mode == 1 ? floor(v.u.f) : ceil(v.u.f);
    if (!isfinite(whole) || whole < -9223372036854775808.0 || whole >= 9223372036854775808.0)
        ahs_fail("`%s` result does not fit in Int", name);
    return ahs_int((int64_t)whole);
}

/* `round(x, places)`: scale, round half away from zero, unscale; the same exact IEEE steps
 * as the interpreter. */
/* `x` rounded at the `p`-th decimal place (before the point when `p` is below 0), by its
   exact value, a half to even (stdlib.rs `round_float_places`). */
static double ahs_py_round_float(double x, int64_t p) {
    double a = fabs(x), v;
    FB b;
    if (!isfinite(x) || x == 0.0) return x;
    fb_init(&b);
    if (p >= 0) {
        if (p > 1100) return x;
        py_fmt_fixed(&b, a, (size_t)p);
        v = strtod(b.p, NULL);
        fb_free(&b);
        return copysign(v, x);
    } else {
        size_t m = (size_t)(-(p + 1)) + 1, k, i, hn;
        int more = a != trunc(a), up, cmp = 0;
        char *head;
        if (m > 400) return copysign(0.0, x);
        py_fmt_fixed(&b, trunc(a), 0);
        k = b.len;
        head = (char *)malloc(k + m + 3);
        if (!head) ahs_fail("out of memory");
        /* the digits kept, and the part cut off against one half of the place kept */
        if (k > m) {
            hn = k - m;
            memcpy(head + 1, b.p, hn);
            for (i = 0; i < m && !cmp; i++) {
                char h = i == 0 ? '5' : '0', t = b.p[hn + i];
                cmp = t > h ? 1 : t < h ? -1 : 0;
            }
        } else {
            hn = 1;
            head[1] = '0';
            for (i = 0; i < m && !cmp; i++) {
                char h = i == 0 ? '5' : '0', t = i + k < m ? '0' : b.p[i + k - m];
                cmp = t > h ? 1 : t < h ? -1 : 0;
            }
        }
        fb_free(&b);
        up = cmp > 0 || (cmp == 0 && (more || ((head[hn] - '0') & 1)));
        head[0] = '0';
        if (up) {
            for (i = hn; i > 0; i--) {
                if (head[i] == '9') {
                    head[i] = '0';
                } else {
                    head[i]++;
                    break;
                }
            }
            if (i == 0) head[0] = '1';
        }
        for (i = 0; i < m; i++) head[hn + 1 + i] = '0';
        head[hn + 1 + m] = '\0';
        v = strtod(head, NULL);
        free(head);
        return copysign(v, x);
    }
}

AHS_FN AV ahs_f_round_places(AV x, AV places) {
    static const double pow10[16] = {1e0, 1e1, 1e2,  1e3,  1e4,  1e5,  1e6,  1e7,
                                     1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15};
    volatile double scaled;
    if (ahs_py_order) {
        /* Python's `round(x, n)` (stdlib.rs `python_round`) */
        int64_t p, n;
        if (places.tag == AT_UNIT) return ahs_f_whole(x, 0);
        if (places.tag == AT_INT) p = places.u.i;
        else if (places.tag == AT_BOOL) p = places.u.b ? 1 : 0;
        else ahs_fail("TypeError: '%s' object cannot be interpreted as an integer", ahs_kind_name(places));
        if (x.tag == AT_FLOAT) return ahs_float(ahs_py_round_float(x.u.f, p));
        if (x.tag != AT_INT && x.tag != AT_BOOL)
            ahs_fail("TypeError: type %s doesn't define __round__ method", ahs_kind_name(x));
        n = x.tag == AT_INT ? x.u.i : (x.u.b ? 1 : 0);
        if (p >= 0) return ahs_int(n);
        if (p < -19) return ahs_int(0);
        if (p == -19) {
            /* the nearest multiple of 10^19 is 0, or out of reach of an Int */
            if (n > 5000000000000000000LL || n < -5000000000000000000LL) ahs_fail("Integer overflow");
            return ahs_int(0);
        }
        {
            int64_t unit = 1, q, r, whole, k;
            for (k = 0; k < -p; k++) unit *= 10;
            q = n / unit;
            r = n % unit;
            if (r < 0) {
                r += unit;
                q -= 1;
            }
            if (2 * r > unit || (2 * r == unit && (q % 2 != 0))) q += 1;
            if (__builtin_mul_overflow(q, unit, &whole)) ahs_fail("Integer overflow");
            return ahs_int(whole);
        }
    }
    if (places.tag != AT_INT || places.u.i < 0 || places.u.i > 15)
        ahs_fail("`round` places must be an Int from 0 to 15");
    if (x.tag == AT_INT) return x;
    if (x.tag == AT_BIG) return ahs_retain(x);
    if (x.tag != AT_FLOAT) ahs_fail("`round` expects a number, found %s", ahs_type_name(x));
    scaled = x.u.f * pow10[places.u.i];
    if (!isfinite(scaled)) return x;
    return ahs_float(round(scaled) / pow10[places.u.i]);
}

/* `fmt(value, format)` and "{value:format}". The format is read as `parse_format` in
 * stdlib.rs reads it, and every message is the interpreter's. */
static AHS_NORETURN void ahs_fmt_unknown(const char *spec) {
    ahs_fail("Unknown format `%s`; write `.2f` (decimal places), `>8` `<8` `^8` (width, with "
             "the side the value goes to), `05` (zeros in front), or a mix such as `>10.2f`",
             spec);
}

static int ahs_fmt_is_align(char c) { return c == '<' || c == '>' || c == '^'; }

/* The digits at s[*i..]: -1 when there are none, -2 when they say more than `limit`. */
static long ahs_fmt_number(const char *s, size_t n, size_t *i, long limit) {
    long v = 0;
    size_t start = *i;
    while (*i < n && s[*i] >= '0' && s[*i] <= '9') {
        v = v * 10 + (s[*i] - '0');
        if (v > limit) return -2;
        (*i)++;
    }
    return *i > start ? v : -1;
}

AHS_FN AV ahs_f_fmt(AV v, AV spec) {
    static const double pow10[16] = {1e0, 1e1, 1e2,  1e3,  1e4,  1e5,  1e6,  1e7,
                                     1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15};
    const char *s, *fill = NULL;
    size_t n, i = 0, k, first, fill_len = 0, len, pad, left;
    char align = 0, kind = 0;
    int zero = 0, numeric = v.tag == AT_INT || v.tag == AT_FLOAT;
    long width, places = -1, p;
    SB body = {NULL, 0, 0}, out = {NULL, 0, 0};
    /* A program read by Python's rules formats by Python's language (`format_value`). */
    if (ahs_py_order && spec.tag == AT_STR) return ahs_py_fmt(v, spec);
    if (spec.tag != AT_STR)
        ahs_fail("`fmt` expects the format as a String, found %s", ahs_type_name(spec));
    s = spec.u.s->data;
    n = spec.u.s->len;
    first = n ? (size_t)utf8_len((unsigned char)s[0]) : 0;
    if (first && first < n && ahs_fmt_is_align(s[first])) {
        fill = s;
        fill_len = first;
        align = s[first];
        i = first + 1;
    } else if (n && ahs_fmt_is_align(s[0])) {
        align = s[0];
        i = 1;
    }
    if (i < n && s[i] == '0') {
        zero = 1;
        i++;
    }
    width = ahs_fmt_number(s, n, &i, 10000);
    if (width == -2) ahs_fail("A format width is at most 10000");
    if (width < 0) width = 0;
    if (i < n && s[i] == '.') {
        i++;
        places = ahs_fmt_number(s, n, &i, 15);
        if (places == -1) ahs_fmt_unknown(s);
        if (places == -2) ahs_fail("A format has from 0 to 15 decimal places");
    }
    if (i < n && (s[i] == 'f' || s[i] == 'd' || s[i] == 's')) kind = s[i++];
    if (i != n || (places >= 0 && kind != 'f')) ahs_fmt_unknown(s);
    if ((zero || kind == 'f' || kind == 'd') && !numeric)
        ahs_fail("Format `%s` is for a number, found %s", s, ahs_type_name(v));
    if (kind == 'd' && v.tag == AT_FLOAT)
        ahs_fail("Format `%s` is for an Int, found Float; use `.0f`", s);
    p = places < 0 ? 6 : places;
    if (kind == 'f' && v.tag == AT_INT) {
        char tmp[32];
        snprintf(tmp, sizeof tmp, "%lld", (long long)v.u.i);
        sb_puts(&body, tmp);
        if (p > 0) sb_putc(&body, '.');
        for (k = 0; k < (size_t)p; k++) sb_putc(&body, '0');
    } else if (kind == 'f') {
        /* Rounded as `round(x, places)` rounds, printed as every Float prints, then filled
         * up with zeros. */
        double x = v.u.f;
        if (ahs_py_order && isfinite(x)) {
            /* Python's `f"{x:.2f}"`: the exact value rounded half to even (stdlib.rs
             * `fixed_places`), so 2.675 (2.67499999...) gives 2.67 */
            FB fixed;
            fb_init(&fixed);
            if (signbit(x)) fb_putc(&fixed, '-');
            py_fmt_fixed(&fixed, fabs(x), (size_t)p);
            sb_put(&body, fixed.p, fixed.len);
            fb_free(&fixed);
            goto filled;
        }
        if (isfinite(x)) {
            volatile double scaled = x * pow10[p];
            if (isfinite(scaled)) x = round(scaled) / pow10[p];
        }
        sb_put_float(&body, x);
        if (isfinite(x)) {
            char *dot = (char *)memchr(body.p, '.', body.len);
            if (p == 0) {
                if (dot) {
                    body.len = (size_t)(dot - body.p);
                    body.p[body.len] = '\0';
                }
            } else {
                size_t fraction = dot ? body.len - (size_t)(dot - body.p) - 1 : 0;
                if (!dot) sb_putc(&body, '.');
                for (k = fraction; k < (size_t)p; k++) sb_putc(&body, '0');
            }
        }
    } else {
        sb_put_value(&body, v, 0);
    }
filled:
    len = body.p ? utf8_count(body.p, body.len) : 0;
    if (len >= (size_t)width) return sb_finish(&body);
    pad = (size_t)width - len;
    if (!fill) {
        fill = zero ? "0" : " ";
        fill_len = 1;
    }
    if (!align && zero) {
        /* Zeros go between the sign and the digits. */
        size_t sign = body.p[0] == '-' ? 1 : 0;
        sb_put(&out, body.p, sign);
        for (k = 0; k < pad; k++) sb_put(&out, fill, fill_len);
        sb_put(&out, body.p + sign, body.len - sign);
    } else {
        /* A number goes to the right, anything else to the left. */
        char side = align ? align : (numeric ? '>' : '<');
        left = side == '>' ? pad : side == '^' ? pad / 2 : 0;
        for (k = 0; k < left; k++) sb_put(&out, fill, fill_len);
        if (body.p) sb_put(&out, body.p, body.len);
        for (k = left; k < pad; k++) sb_put(&out, fill, fill_len);
    }
    free(body.p);
    return sb_finish(&out);
}

AHS_FN AV ahs_f_sqrt(AV v) {
    double x;
    if (!ahs_is_num(v)) ahs_fail("`sqrt` expects a number, found %s", ahs_type_name(v));
    x = ahs_num(v);
    if (x < 0.0) ahs_fail("`sqrt` of a negative number");
    return ahs_float(sqrt(x));
}

/* Float powers use only the IEEE operations every platform rounds the same way (+ - * /,
 * sqrt and floor) in the interpreter's order (stdlib.rs, `float_power`), so the result has
 * the same bits everywhere: whole exponents by squaring, 0.5 / -0.5 by sqrt, every other
 * exponent as exp(e * ln(b)) in double-double arithmetic. Every step is stored in a
 * `volatile`, so no compiler fuses a multiply with an add or keeps extra precision. */
AHS_FN double ahs_plain_power(double b, uint64_t n) {
    volatile double acc = 1.0, square = b;
    while (n > 0) {
        if (n & 1) acc = acc * square;
        n >>= 1;
        if (n > 0) square = square * square;
    }
    return acc;
}

AHS_FN void ahs_dd_split(double a, double *hi, double *lo) {
    volatile double c = 134217729.0 * a;
    volatile double d = c - a;
    volatile double h = c - d;
    *hi = h;
    *lo = a - h;
}

AHS_FN void ahs_two_prod(double a, double b, double *prod, double *err) {
    volatile double p = a * b, t1, t2, t3, t4, s;
    double ah, al, bh, bl;
    ahs_dd_split(a, &ah, &al);
    ahs_dd_split(b, &bh, &bl);
    t1 = ah * bh;
    t2 = ah * bl;
    t3 = al * bh;
    t4 = al * bl;
    s = t1 - p;
    s = s + t2;
    s = s + t3;
    s = s + t4;
    *prod = p;
    *err = s;
}

AHS_FN void ahs_dd_mul(double xh, double xl, double yh, double yl, double *hi, double *lo) {
    double p, e;
    volatile double t1, t2, cross, err, h, d;
    ahs_two_prod(xh, yh, &p, &e);
    t1 = xh * yl;
    t2 = xl * yh;
    cross = t1 + t2;
    err = e + cross;
    h = p + err;
    d = h - p;
    *hi = h;
    *lo = err - d;
}

AHS_FN double ahs_whole_power(double b, uint64_t n, int negative) {
    double plain, ah = 1.0, al = 0.0, sh = b, sl = 0.0, p, e;
    volatile double q, r, t;
    /* One multiplication is already correctly rounded: `x ** 2` needs no wider arithmetic. */
    if (!negative && (n == 1 || n == 2)) return n == 2 ? b * b : b;
    plain = ahs_plain_power(b, n);
    if (!(fabs(plain) >= 1e-280 && fabs(plain) <= 1e280))
        return negative ? ahs_plain_power(1.0 / b, n) : plain;
    while (n > 0) {
        if (n & 1) ahs_dd_mul(ah, al, sh, sl, &ah, &al);
        n >>= 1;
        if (n > 0) ahs_dd_mul(sh, sl, sh, sl, &sh, &sl);
    }
    if (!negative) return ah;
    q = 1.0 / ah;
    ahs_two_prod(q, ah, &p, &e);
    r = 1.0 - p;
    r = r - e;
    t = q * al;
    r = r - t;
    t = r / ah;
    return q + t;
}

AHS_FN double ahs_inverse_sqrt(double b) {
    volatile double y = 1.0 / sqrt(b), r, t;
    double p, e, hi, lo;
    if (!(isfinite(y) && y >= 1e-140 && y <= 1e140)) return y;
    ahs_two_prod(y, y, &p, &e);
    ahs_dd_mul(p, e, b, 0.0, &hi, &lo);
    r = 1.0 - hi;
    r = r - lo;
    t = 0.5 * y;
    t = t * r;
    return y + t;
}

AHS_FN void ahs_two_sum(double a, double b, double *sum, double *err) {
    volatile double s = a + b, bb, t1, t2, e;
    bb = s - a;
    t1 = s - bb;
    t1 = a - t1;
    t2 = b - bb;
    e = t1 + t2;
    *sum = s;
    *err = e;
}

AHS_FN void ahs_dd_add(double xh, double xl, double yh, double yl, double *hi, double *lo) {
    double s, e0;
    volatile double t, e, h, d;
    ahs_two_sum(xh, yh, &s, &e0);
    t = xl + yl;
    e = e0 + t;
    h = s + e;
    d = h - s;
    *hi = h;
    *lo = e - d;
}

AHS_FN void ahs_dd_div(double xh, double xl, double yh, double yl, double *hi, double *lo) {
    volatile double q1 = xh / yh, q2, h, d;
    double ph, pl, rh, rl;
    ahs_dd_mul(yh, yl, q1, 0.0, &ph, &pl);
    ahs_dd_add(xh, xl, -ph, -pl, &rh, &rl);
    q2 = rh / yh;
    h = q1 + q2;
    d = h - q1;
    *hi = h;
    *lo = q2 - d;
}

/* 2^n for n in -1022..1023. */
AHS_FN double ahs_power_of_two(int64_t n) {
    uint64_t bits = (uint64_t)(n + 1023) << 52;
    double out;
    memcpy(&out, &bits, sizeof out);
    return out;
}

AHS_FN double ahs_scale_by_power_of_two(double value, int64_t n) {
    volatile double x = value;
    while (n > 1000) {
        x = x * ahs_power_of_two(1000);
        n -= 1000;
    }
    while (n < -1000) {
        x = x * ahs_power_of_two(-1000);
        n += 1000;
    }
    x = x * ahs_power_of_two(n);
    return x;
}

#define AHS_LN2_HI 0.6931471805599453
#define AHS_LN2_LO 2.3190468138462996e-17

/* ln(x) for a finite x > 0, as a double-double (stdlib.rs, `dd_ln`). */
AHS_FN void ahs_dd_ln(double value, double *hi, double *lo) {
    volatile double x = value, m;
    uint64_t bits;
    int64_t k = 0;
    double dh, dl, zh, zl, z2h, z2l, sh, sl, th, tl, kh, kl, odd;
    memcpy(&bits, &value, sizeof bits);
    if (((bits >> 52) & 0x7ff) == 0) {
        x = x * 18014398509481984.0;
        k = -54;
        value = x;
        memcpy(&bits, &value, sizeof bits);
    }
    k += (int64_t)((bits >> 52) & 0x7ff) - 1023;
    bits = (bits & ~((uint64_t)0x7ff << 52)) | ((uint64_t)1023 << 52);
    memcpy(&value, &bits, sizeof value);
    m = value;
    if (m >= 1.4142135623730951) {
        m = m * 0.5;
        k += 1;
    }
    ahs_two_sum(m, 1.0, &dh, &dl);
    x = m - 1.0;
    ahs_dd_div(x, 0.0, dh, dl, &zh, &zl);
    ahs_dd_mul(zh, zl, zh, zl, &z2h, &z2l);
    ahs_dd_div(1.0, 0.0, 45.0, 0.0, &sh, &sl);
    for (odd = 43.0; odd >= 1.0; odd -= 2.0) {
        ahs_dd_mul(sh, sl, z2h, z2l, &sh, &sl);
        ahs_dd_div(1.0, 0.0, odd, 0.0, &th, &tl);
        ahs_dd_add(sh, sl, th, tl, &sh, &sl);
    }
    ahs_dd_mul(zh, zl, sh, sl, &th, &tl);
    ahs_dd_mul(AHS_LN2_HI, AHS_LN2_LO, (double)k, 0.0, &kh, &kl);
    ahs_dd_add(kh, kl, 2.0 * th, 2.0 * tl, hi, lo);
}

/* e ** (th + tl), rounded to a double (stdlib.rs, `dd_exp`). */
AHS_FN double ahs_dd_exp(double th, double tl) {
    volatile double scaled = th * 1.4426950408889634, sum;
    double n, sh, sl, rh, rl, ah = 1.0, al = 0.0, ph, pl, term;
    int i;
    scaled = scaled + 0.5;
    n = floor(scaled);
    ahs_dd_mul(AHS_LN2_HI, AHS_LN2_LO, n, 0.0, &sh, &sl);
    ahs_dd_add(th, tl, -sh, -sl, &rh, &rl);
    rh *= 0.001953125;
    rl *= 0.001953125;
    for (term = 11.0; term >= 1.0; term -= 1.0) {
        ahs_dd_mul(ah, al, rh, rl, &ph, &pl);
        ahs_dd_div(ph, pl, term, 0.0, &ph, &pl);
        ahs_dd_add(1.0, 0.0, ph, pl, &ah, &al);
    }
    for (i = 0; i < 9; i++) ahs_dd_mul(ah, al, ah, al, &ah, &al);
    sum = ah + al;
    /* `n as i64` of the interpreter: not a number is 0 there. Left to the processor it is the
       smallest Int, and the scaling below would not end (`1 ** 1e308`, where the product
       above is not a number). */
    return ahs_scale_by_power_of_two(sum, isnan(n) ? 0 : (int64_t)n);
}

#pragma STDC FP_CONTRACT OFF
/* ------------------------------------------------ deterministic math (det_math.rs)
 * sin, cos, tan, asin, acos, atan, atan2, exp, log, log2, log10 and hypot with the same
 * bits on every platform: the steps of det_math.rs, one for one. The pragma above keeps every
 * rounding apart: no compiler fuses a multiply with an add here. */

typedef struct {
    double h, l;
} ADm;

static inline ADm dm(double h, double l) {
    ADm r;
    r.h = h;
    r.l = l;
    return r;
}
static ADm dm_neg(ADm x) { return dm(-x.h, -x.l); }
static inline ADm dm_two_sum(double a, double b) {
    double s = a + b, bb = s - a;
    return dm(s, (a - (s - bb)) + (b - bb));
}
static inline ADm dm_two_prod(double a, double b) {
    double p = a * b, ca = 134217729.0 * a, cb = 134217729.0 * b;
    double ah = ca - (ca - a), al = a - ah, bh = cb - (cb - b), bl = b - bh;
    return dm(p, ((ah * bh - p) + ah * bl + al * bh) + al * bl);
}
static inline ADm dm_add(ADm x, ADm y) {
    ADm se = dm_two_sum(x.h, y.h);
    double e = se.l + (x.l + y.l), hi = se.h + e;
    return dm(hi, e - (hi - se.h));
}
static inline ADm dm_mul(ADm x, ADm y) {
    ADm pe = dm_two_prod(x.h, y.h);
    double err = pe.l + (x.h * y.l + x.l * y.h), hi = pe.h + err;
    return dm(hi, err - (hi - pe.h));
}
static inline ADm dm_div(ADm x, ADm y) {
    double q1 = x.h / y.h, q2, hi;
    ADm p = dm_mul(y, dm(q1, 0.0)), r = dm_add(x, dm(-p.h, -p.l));
    q2 = r.h / y.h;
    hi = q1 + q2;
    return dm(hi, q2 - (hi - q1));
}
static double dm_round(ADm x) {
    double s = x.h + x.l;
    return s;
}

static const double AHS_PIO2[4] = {1.5707963267948966, 6.123233995736766e-17,
                                   -1.4973849048591698e-33, 5.562271104316826e-50};
#define AHS_PIO2_DD dm(1.5707963267948966, 6.123233995736766e-17)
#define AHS_PI_DD dm(3.141592653589793, 1.2246467991473532e-16)
#define AHS_PIO4_DD dm(0.7853981633974483, 3.061616997868383e-17)
#define AHS_LN10_DD dm(2.302585092994046, -2.1707562233822494e-16)
#define AHS_QUICK_ERR 1.3552527156068805e-20

static const double AHS_INV_FACT_DD[8][2] = {
    {1.0, 0.0},
    {1.0, 0.0},
    {0.5, 0.0},
    {0.16666666666666666, 9.25185853854297e-18},
    {0.041666666666666664, 2.3129646346357427e-18},
    {0.008333333333333333, 1.1564823173178714e-19},
    {0.001388888888888889, -5.300543954373577e-20},
    {0.0001984126984126984, 1.7209558293420705e-22},
};
#define AHS_IFD(k) dm(AHS_INV_FACT_DD[k][0], AHS_INV_FACT_DD[k][1])
static const double AHS_INV_FACT[30] = {
    1.0, 1.0, 0.5, 0.16666666666666666, 0.041666666666666664, 0.008333333333333333,
    0.001388888888888889, 0.0001984126984126984, 2.48015873015873e-05, 2.7557319223985893e-06,
    2.755731922398589e-07, 2.505210838544172e-08, 2.08767569878681e-09, 1.6059043836821613e-10,
    1.1470745597729725e-11, 7.647163731819816e-13, 4.779477332387385e-14,
    2.8114572543455206e-15, 1.5619206968586225e-16, 8.22063524662433e-18,
    4.110317623312165e-19, 1.9572941063391263e-20, 8.896791392450574e-22,
    3.868170170630684e-23, 1.6117375710961184e-24, 6.446950284384474e-26,
    2.4795962632247976e-27, 9.183689863795546e-29, 3.279889237069838e-30,
    1.1309962886447716e-31};
#define AHS_THIRD dm(0.3333333333333333, 1.850371707708594e-17)
#define AHS_FIFTH dm(0.2, -1.1102230246251566e-17)
#define AHS_SEVENTH dm(0.14285714285714285, 7.93016446160826e-18)
static const double AHS_ATAN_EIGHTHS[9][2] = {
    {0.0, 0.0},
    {0.12435499454676144, -3.1253241424539383e-18},
    {0.24497866312686414, 1.0698755618734451e-17},
    {0.35877067027057225, -2.4623815582638635e-17},
    {0.4636476090008061, 2.2698777452961687e-17},
    {0.5585993153435624, -5.4556305485916264e-18},
    {0.6435011087932844, 1.5834785051444286e-17},
    {0.7188299996216245, -2.1478388444456983e-17},
    {0.7853981633974483, 3.061616997868383e-17},
};
static const uint64_t AHS_TWO_OVER_PI[22] = {
    0xa2f9836e4e441529ULL, 0xfc2757d1f534ddc0ULL, 0xdb6295993c439041ULL, 0xfe5163abdebbc561ULL,
    0xb7246e3a424dd2e0ULL, 0x06492eea09d1921cULL, 0xfe1deb1cb129a73eULL, 0xe88235f52ebb4484ULL,
    0xe99c7026b45f7e41ULL, 0x3991d639835339f4ULL, 0x9c845f8bbdf9283bULL, 0x1ff897ffde05980fULL,
    0xef2f118b5a0a6d1fULL, 0x6d367ecf27cb09b7ULL, 0x4f463f669e5fea2dULL, 0x7527bac7ebe5f17bULL,
    0x3d0739f78a5292eaULL, 0x6bfb5fb11f8d5d08ULL, 0x56033046fc7b6babULL, 0xf0cfbc209af4361dULL,
    0xa9e391615ee61b08ULL, 0x6599855f14a06840ULL};

static uint64_t dm_bits(double x) {
    uint64_t b;
    memcpy(&b, &x, sizeof b);
    return b;
}
static double dm_from_bits(uint64_t b) {
    double x;
    memcpy(&x, &b, sizeof x);
    return x;
}

static ADm dm_sqrt(ADm x) {
    double s = sqrt(x.h), p, e;
    double r, t, two_s;
    ADm pe;
    if (s == 0.0) return dm(0.0, 0.0);
    pe = dm_two_prod(s, s);
    p = pe.h;
    e = pe.l;
    r = x.h - p;
    r = r - e;
    r = r + x.l;
    two_s = 2.0 * s;
    t = r / two_s;
    return dm_two_sum(s, t);
}

static uint32_t dm_bit_of_two_over_pi(int64_t i) {
    if (i < 1) return 0;
    i -= 1;
    return (uint32_t)((AHS_TWO_OVER_PI[i / 64] >> (63 - (i % 64))) & 1);
}

/* x mod pi/2 for a finite x >= 0 (det_math.rs, `reduce`). */
static ADm dm_reduce(double x, uint32_t *quarter_out) {
    uint64_t bits, m;
    int64_t e;
    uint32_t window[6], ml[2], limbs[8], low[6], quarter, v;
    uint64_t prod[8][2]; /* each slot as a high and a low 64-bit half */
    int j, b, k, a, negative = 0;
    uint64_t carry_hi, carry_lo;
    uint64_t hi_bits, lo_bits;
    ADm f, r;
    if (x <= 0.7853981633974483) {
        *quarter_out = 0;
        return dm(x, 0.0);
    }
    if (x < 4503599627370496.0) {
        double scaled = x * 0.6366197723675814;
        double kk;
        scaled = scaled + 0.5;
        kk = floor(scaled);
        r = dm(x, 0.0);
        for (j = 0; j < 4; j++) r = dm_add(r, dm_neg(dm_two_prod(kk, AHS_PIO2[j])));
        *quarter_out = (uint32_t)fmod(kk, 4.0);
        return r;
    }
    bits = dm_bits(x);
    e = (int64_t)((bits >> 52) & 0x7ff) - 1075;
    m = (bits & ((1ULL << 52) - 1)) | (1ULL << 52);
    for (j = 0; j < 6; j++) {
        v = 0;
        for (b = 0; b < 32; b++) v = (v << 1) | dm_bit_of_two_over_pi(e - 1 + (int64_t)j * 32 + b);
        window[j] = v;
    }
    ml[0] = (uint32_t)(m >> 32);
    ml[1] = (uint32_t)m;
    memset(prod, 0, sizeof prod);
    for (a = 0; a < 2; a++) {
        for (b = 0; b < 6; b++) {
            uint64_t p = (uint64_t)ml[a] * (uint64_t)window[b];
            uint64_t *slot = prod[a + b + 1];
            uint64_t before = slot[1];
            slot[1] += p;
            if (slot[1] < before) slot[0] += 1;
        }
    }
    carry_hi = 0;
    carry_lo = 0;
    for (k = 7; k >= 0; k--) {
        /* value = prod[k] + carry, a number of up to 128 bits */
        uint64_t lo = prod[k][1] + carry_lo;
        uint64_t hi = prod[k][0] + carry_hi + (lo < carry_lo ? 1 : 0);
        limbs[k] = (uint32_t)lo;
        carry_lo = (lo >> 32) | (hi << 32);
        carry_hi = hi >> 32;
    }
    for (k = 0; k < 6; k++) low[k] = limbs[k + 2];
    quarter = low[0] >> 30;
    low[0] &= 0x3fffffffU;
    if (low[0] & 0x20000000U) {
        int64_t borrow = 0;
        quarter = (quarter + 1) & 3;
        negative = 1;
        for (k = 5; k >= 0; k--) {
            int64_t top = k == 0 ? 0x40000000LL : 0;
            int64_t vv = top - (int64_t)low[k] - borrow;
            if (vv < 0) {
                low[k] = (uint32_t)(vv + (1LL << 32));
                borrow = 1;
            } else {
                low[k] = (uint32_t)vv;
                borrow = 0;
            }
        }
    }
    hi_bits = 0;
    lo_bits = 0;
    for (b = 0; b < 106; b++) {
        int pos = b + 2;
        uint64_t bit = (low[pos / 32] >> (31 - pos % 32)) & 1;
        if (b < 53)
            hi_bits = (hi_bits << 1) | bit;
        else
            lo_bits = (lo_bits << 1) | bit;
    }
    {
        double hv = (double)hi_bits, lv = (double)lo_bits;
        hv = hv * 1.1102230246251565e-16;
        lv = lv * 1.232595164407831e-32;
        f = dm_two_sum(hv, lv);
    }
    r = dm_mul(f, AHS_PIO2_DD);
    if (negative) r = dm_neg(r);
    *quarter_out = quarter;
    return r;
}

static int dm_settled(ADm v, double rel, double *out) {
    ADm s = dm_two_sum(v.h, v.l);
    double h = s.h, l = s.l, a, e, up, down, lm;
    double t1, t2, half_up, half_down;
    uint64_t bits;
    if (!isfinite(h)) return 0;
    if (h == 0.0) {
        if (l == 0.0) {
            *out = h;
            return 1;
        }
        return 0;
    }
    a = fabs(h);
    if (a < 1e-290) return 0;
    e = a * rel;
    bits = dm_bits(a);
    up = dm_from_bits(bits + 1) - a;
    down = a - dm_from_bits(bits - 1);
    lm = h > 0.0 ? l : -l;
    t1 = lm + e;
    t2 = lm - e;
    half_up = up * 0.5;
    half_down = -down * 0.5;
    if (t1 < half_up && t2 > half_down) {
        *out = h;
        return 1;
    }
    return 0;
}

static ADm dm_sin_quick(ADm r) {
    ADm z = dm_mul(r, r), a;
    double zh = z.h;
    double p = AHS_INV_FACT[29], t;
    int k;
    for (k = 27; k >= 9; k -= 2) {
        t = zh * p;
        p = AHS_INV_FACT[k] - t;
    }
    a = dm_add(dm_neg(AHS_IFD(7)), dm_mul(z, dm(p, 0.0)));
    a = dm_add(AHS_IFD(5), dm_mul(z, a));
    a = dm_add(dm_neg(AHS_IFD(3)), dm_mul(z, a));
    return dm_add(r, dm_mul(r, dm_mul(z, a)));
}

static ADm dm_cos_quick(ADm r) {
    ADm z = dm_mul(r, r), a;
    double zh = z.h;
    double p = AHS_INV_FACT[28], t;
    int k;
    for (k = 26; k >= 8; k -= 2) {
        t = zh * p;
        p = AHS_INV_FACT[k] - t;
    }
    a = dm_add(dm_neg(AHS_IFD(6)), dm_mul(z, dm(p, 0.0)));
    a = dm_add(AHS_IFD(4), dm_mul(z, a));
    a = dm_add(dm(-0.5, 0.0), dm_mul(z, a));
    return dm_add(dm(1.0, 0.0), dm_mul(z, a));
}

static void dm_turn(uint32_t q, ADm *s, ADm *c) {
    ADm s0 = *s, c0 = *c;
    switch (q) {
    case 0: break;
    case 1: *s = c0; *c = dm_neg(s0); break;
    case 2: *s = dm_neg(s0); *c = dm_neg(c0); break;
    default: *s = dm_neg(c0); *c = s0; break;
    }
}

static int dm_sin_cos_quick(double x, ADm *s, ADm *c) {
    double ax = fabs(x);
    uint32_t q;
    ADm r;
    if (ax >= 1048576.0) return 0;
    r = dm_reduce(ax, &q);
    if (fabs(r.h) < 9.313225746154785e-10 && ax > 0.7853981633974483) return 0;
    *s = dm_sin_quick(r);
    *c = dm_cos_quick(r);
    dm_turn(q, s, c);
    if (x < 0.0) *s = dm_neg(*s);
    return 1;
}

static ADm dm_atan_quick(ADm x) {
    double scaled, q, t1, inv;
    double j, c, wh, odd;
    ADm t, w, a;
    if (x.h > 1.0) return dm_add(AHS_PIO2_DD, dm_neg(dm_atan_quick(dm_div(dm(1.0, 0.0), x))));
    scaled = x.h * 8.0;
    scaled = scaled + 0.5;
    j = floor(scaled);
    c = j * 0.125;
    t = dm_div(dm_add(x, dm(-c, 0.0)), dm_add(dm(1.0, 0.0), dm_mul(x, dm(c, 0.0))));
    w = dm_mul(t, t);
    wh = w.h;
    q = 1.0 / 23.0;
    for (odd = 21.0; odd >= 5.0; odd -= 2.0) {
        t1 = wh * q;
        inv = 1.0 / odd;
        q = inv - t1;
    }
    a = dm_add(dm_neg(AHS_THIRD), dm_mul(w, dm(q, 0.0)));
    a = dm_add(dm(1.0, 0.0), dm_mul(w, a));
    return dm_add(dm(AHS_ATAN_EIGHTHS[(int)j][0], AHS_ATAN_EIGHTHS[(int)j][1]), dm_mul(t, a));
}

/* x = m * 2^k with m in [sqrt(1/2), sqrt(2)) (stdlib.rs, `split_exponent`). */
static double dm_split_exponent(double value, int64_t *k_out) {
    double x = value, m;
    uint64_t bits;
    int64_t k = 0;
    bits = dm_bits(value);
    if (((bits >> 52) & 0x7ff) == 0) {
        x = x * 18014398509481984.0;
        k = -54;
        value = x;
        bits = dm_bits(value);
    }
    k += (int64_t)((bits >> 52) & 0x7ff) - 1023;
    bits = (bits & ~((uint64_t)0x7ff << 52)) | ((uint64_t)1023 << 52);
    m = dm_from_bits(bits);
    if (m >= 1.4142135623730951) {
        m = m * 0.5;
        k += 1;
    }
    *k_out = k;
    return m;
}

static ADm dm_ln_quick(double x) {
    int64_t k;
    double m = dm_split_exponent(x, &k), wh, odd;
    double mm1 = m - 1.0, q, t1, inv;
    ADm z, w, a, lnm;
    z = dm_div(dm(mm1, 0.0), dm_two_sum(m, 1.0));
    w = dm_mul(z, z);
    wh = w.h;
    q = 1.0 / 29.0;
    for (odd = 27.0; odd >= 9.0; odd -= 2.0) {
        t1 = wh * q;
        inv = 1.0 / odd;
        q = inv + t1;
    }
    a = dm_add(AHS_SEVENTH, dm_mul(w, dm(q, 0.0)));
    a = dm_add(AHS_FIFTH, dm_mul(w, a));
    a = dm_add(AHS_THIRD, dm_mul(w, a));
    a = dm_add(dm(1.0, 0.0), dm_mul(w, a));
    lnm = dm_mul(z, a);
    return dm_add(dm_mul(dm(AHS_LN2_HI, AHS_LN2_LO), dm((double)k, 0.0)),
                  dm(2.0 * lnm.h, 2.0 * lnm.l));
}

static int dm_exp_quick(ADm t, double slack, double *out) {
    double scaled, q, t1, err;
    double n, rh, v;
    int k;
    ADm r, a;
    if (!(t.h > -707.0 && t.h < 709.0)) return 0;
    scaled = t.h * 1.4426950408889634;
    scaled = scaled + 0.5;
    n = floor(scaled);
    r = dm_add(t, dm_neg(dm_mul(dm(AHS_LN2_HI, AHS_LN2_LO), dm(n, 0.0))));
    rh = r.h;
    q = AHS_INV_FACT[18];
    for (k = 17; k >= 6; k--) {
        t1 = rh * q;
        q = AHS_INV_FACT[k] + t1;
    }
    a = dm_add(AHS_IFD(5), dm_mul(r, dm(q, 0.0)));
    a = dm_add(AHS_IFD(4), dm_mul(r, a));
    a = dm_add(AHS_IFD(3), dm_mul(r, a));
    a = dm_add(dm(0.5, 0.0), dm_mul(r, a));
    a = dm_add(dm(1.0, 0.0), dm_mul(r, a));
    a = dm_add(dm(1.0, 0.0), dm_mul(r, a));
    err = AHS_QUICK_ERR + slack;
    if (!dm_settled(a, err, &v)) return 0;
    *out = ahs_scale_by_power_of_two(v, (int64_t)n);
    return 1;
}

/* b ** e for finite b > 0 and e, the quick way (det_math.rs, `power_quick`). */
static int dm_power_quick(double b, double e, double *out) {
    ADm t = dm_mul(dm_ln_quick(b), dm(e, 0.0));
    double slack = fabs(t.h) * AHS_QUICK_ERR;
    return dm_exp_quick(t, slack, out);
}

static ADm dm_sin_kernel(ADm r) {
    ADm z = dm_mul(r, r), acc = dm(1.0, 0.0);
    double j;
    double d, j2;
    for (j = 14.0; j >= 1.0; j -= 1.0) {
        j2 = 2.0 * j;
        d = j2 + 1.0;
        d = j2 * d;
        acc = dm_add(dm(1.0, 0.0), dm_neg(dm_div(dm_mul(z, acc), dm(d, 0.0))));
    }
    return dm_mul(r, acc);
}

static ADm dm_cos_kernel(ADm r) {
    ADm z = dm_mul(r, r), acc = dm(1.0, 0.0);
    double j;
    double d, j2;
    for (j = 14.0; j >= 1.0; j -= 1.0) {
        j2 = 2.0 * j;
        d = j2 - 1.0;
        d = d * j2;
        acc = dm_add(dm(1.0, 0.0), dm_neg(dm_div(dm_mul(z, acc), dm(d, 0.0))));
    }
    return acc;
}

static void dm_sin_cos(double x, ADm *s, ADm *c) {
    uint32_t q;
    ADm r = dm_reduce(fabs(x), &q);
    *s = dm_sin_kernel(r);
    *c = dm_cos_kernel(r);
    dm_turn(q, s, c);
    if (x < 0.0) *s = dm_neg(*s);
}

static ADm dm_atan_dd(ADm x) {
    ADm t, z, acc, a, root;
    double odd;
    int i;
    if (x.h > 1.0) return dm_add(AHS_PIO2_DD, dm_neg(dm_atan_dd(dm_div(dm(1.0, 0.0), x))));
    t = x;
    for (i = 0; i < 3; i++) {
        root = dm_sqrt(dm_add(dm(1.0, 0.0), dm_mul(t, t)));
        t = dm_div(t, dm_add(dm(1.0, 0.0), root));
    }
    z = dm_mul(t, t);
    acc = dm_div(dm(1.0, 0.0), dm(33.0, 0.0));
    for (odd = 31.0; odd >= 1.0; odd -= 2.0) acc = dm_add(dm_div(dm(1.0, 0.0), dm(odd, 0.0)), dm_neg(dm_mul(z, acc)));
    a = dm_mul(t, acc);
    return dm(a.h * 8.0, a.l * 8.0);
}

static double dm_atan(double x) {
    double v;
    if (isnan(x) || x == 0.0) return x;
    if (isinf(x)) return copysign(1.5707963267948966, x);
    if (!dm_settled(dm_atan_quick(dm(fabs(x), 0.0)), AHS_QUICK_ERR, &v))
        v = dm_round(dm_atan_dd(dm(fabs(x), 0.0)));
    return copysign(v, x);
}

static double dm_atan2(double y, double x) {
    ADm ratio, a;
    double v;
    if (isnan(y) || isnan(x)) return NAN;
    if (y == 0.0) return (x > 0.0 || (x == 0.0 && !signbit(x))) ? y : copysign(3.141592653589793, y);
    if (x == 0.0) return copysign(1.5707963267948966, y);
    if (isinf(y)) {
        double r = isinf(x) ? (x > 0.0 ? 0.7853981633974483 : dm_round(dm_mul(AHS_PIO4_DD, dm(3.0, 0.0))))
                            : 1.5707963267948966;
        return copysign(r, y);
    }
    if (isinf(x)) return x > 0.0 ? copysign(0.0, y) : copysign(3.141592653589793, y);
    ratio = dm_div(dm(fabs(y), 0.0), dm(fabs(x), 0.0));
    if (isinf(ratio.h) || ratio.h == 0.0 || !isnormal(ratio.h)) {
        a = isinf(ratio.h) ? AHS_PIO2_DD : dm_atan_dd(ratio);
        if (x < 0.0) a = dm_add(AHS_PI_DD, dm_neg(a));
        return copysign(dm_round(a), y);
    }
    a = dm_atan_quick(ratio);
    if (x < 0.0) a = dm_add(AHS_PI_DD, dm_neg(a));
    if (!dm_settled(a, 2.0 * AHS_QUICK_ERR, &v)) {
        a = dm_atan_dd(ratio);
        if (x < 0.0) a = dm_add(AHS_PI_DD, dm_neg(a));
        v = dm_round(a);
    }
    return copysign(v, y);
}

static ADm dm_root_one_minus_square(double ax) {
    return dm_sqrt(dm_mul(dm_two_sum(1.0, -ax), dm_two_sum(1.0, ax)));
}

static void dm_fail_domain(const char *name, double x) {
    AV shown = ahs_to_str(ahs_float(x));
    if (!strcmp(name, "sin") || !strcmp(name, "cos") || !strcmp(name, "tan"))
        ahs_fail("`%s` of an infinite number (%s)", name, shown.u.s->data);
    if (!strcmp(name, "asin") || !strcmp(name, "acos"))
        ahs_fail("`%s` needs a number from -1 to 1, found %s", name, shown.u.s->data);
    if (!strcmp(name, "exp")) ahs_fail("`exp(%s)` is too large for a Float", shown.u.s->data);
    ahs_fail("`%s` needs a positive number, found %s", name, shown.u.s->data);
}

static double dm_need_num(AV v, const char *name) {
    if (!ahs_is_num(v)) ahs_fail("`%s` expects a number, found %s", name, ahs_type_name(v));
    return ahs_num(v);
}

AHS_FN AV ahs_f_sin(AV v) {
    double x = dm_need_num(v, "sin"), out;
    ADm s, c;
    if (isnan(x) || x == 0.0) return ahs_float(x);
    if (isinf(x)) dm_fail_domain("sin", x);
    if (dm_sin_cos_quick(x, &s, &c) && dm_settled(s, AHS_QUICK_ERR, &out)) return ahs_float(out);
    dm_sin_cos(x, &s, &c);
    return ahs_float(dm_round(s));
}

AHS_FN AV ahs_f_cos(AV v) {
    double x = dm_need_num(v, "cos"), out;
    ADm s, c;
    if (isnan(x)) return ahs_float(x);
    if (isinf(x)) dm_fail_domain("cos", x);
    if (dm_sin_cos_quick(x, &s, &c) && dm_settled(c, AHS_QUICK_ERR, &out)) return ahs_float(out);
    dm_sin_cos(x, &s, &c);
    return ahs_float(dm_round(c));
}

AHS_FN AV ahs_f_tan(AV v) {
    double x = dm_need_num(v, "tan"), out;
    ADm s, c;
    if (isnan(x) || x == 0.0) return ahs_float(x);
    if (isinf(x)) dm_fail_domain("tan", x);
    if (dm_sin_cos_quick(x, &s, &c) && dm_settled(dm_div(s, c), 2.0 * AHS_QUICK_ERR, &out))
        return ahs_float(out);
    dm_sin_cos(x, &s, &c);
    return ahs_float(dm_round(dm_div(s, c)));
}

AHS_FN AV ahs_f_atan(AV v) { return ahs_float(dm_atan(dm_need_num(v, "atan"))); }

AHS_FN AV ahs_f_atan2(AV y, AV x) {
    double yy = dm_need_num(y, "atan2"), xx = dm_need_num(x, "atan2");
    return ahs_float(dm_atan2(yy, xx));
}

AHS_FN AV ahs_f_asin(AV v) {
    double x = dm_need_num(v, "asin"), out;
    ADm ratio;
    if (isnan(x)) return ahs_float(x);
    if (fabs(x) > 1.0) dm_fail_domain("asin", x);
    if (x == 0.0) return ahs_float(x);
    if (fabs(x) == 1.0) return ahs_float(copysign(1.5707963267948966, x));
    ratio = dm_div(dm(fabs(x), 0.0), dm_root_one_minus_square(fabs(x)));
    if (!dm_settled(dm_atan_quick(ratio), 2.0 * AHS_QUICK_ERR, &out)) out = dm_round(dm_atan_dd(ratio));
    return ahs_float(copysign(out, x));
}

AHS_FN AV ahs_f_acos(AV v) {
    double x = dm_need_num(v, "acos"), out;
    ADm ratio, a;
    if (isnan(x)) return ahs_float(x);
    if (fabs(x) > 1.0) dm_fail_domain("acos", x);
    if (x == 1.0) return ahs_float(0.0);
    if (x == -1.0) return ahs_float(3.141592653589793);
    if (x == 0.0) return ahs_float(1.5707963267948966);
    ratio = dm_div(dm_root_one_minus_square(fabs(x)), dm(fabs(x), 0.0));
    a = dm_atan_quick(ratio);
    if (x < 0.0) a = dm_add(AHS_PI_DD, dm_neg(a));
    if (!dm_settled(a, 2.0 * AHS_QUICK_ERR, &out)) {
        a = dm_atan_dd(ratio);
        if (x < 0.0) a = dm_add(AHS_PI_DD, dm_neg(a));
        out = dm_round(a);
    }
    return ahs_float(out);
}

AHS_FN AV ahs_f_exp(AV v) {
    double x = dm_need_num(v, "exp"), out;
    if (isnan(x) || x == INFINITY) return ahs_float(x);
    if (x < -746.0) return ahs_float(0.0);
    if (x > 710.0) dm_fail_domain("exp", x);
    if (dm_exp_quick(dm(x, 0.0), 0.0, &out)) return ahs_float(out);
    out = ahs_dd_exp(x, 0.0);
    if (isinf(out)) dm_fail_domain("exp", x);
    return ahs_float(out);
}

/* The logarithm of x in a base given as its natural logarithm (`has_base` 0 for ln). */
static int dm_log_in(double x, int has_base, ADm base, double *out) {
    ADm quick;
    double lh, ll;
    int ok;
    if (isnan(x)) {
        *out = x;
        return 1;
    }
    if (x <= 0.0) return 0;
    if (x == INFINITY) {
        *out = x;
        return 1;
    }
    quick = dm_ln_quick(x);
    ok = has_base ? dm_settled(dm_div(quick, base), 2.0 * AHS_QUICK_ERR, out)
                  : dm_settled(quick, AHS_QUICK_ERR, out);
    if (ok) return 1;
    ahs_dd_ln(x, &lh, &ll);
    *out = has_base ? dm_round(dm_div(dm(lh, ll), base)) : dm_round(dm(lh, ll));
    return 1;
}

AHS_FN AV ahs_f_log(AV v) {
    double x = dm_need_num(v, "log"), out;
    if (!dm_log_in(x, 0, dm(0.0, 0.0), &out)) dm_fail_domain("log", x);
    return ahs_float(out);
}

AHS_FN AV ahs_f_log_base(AV v, AV b) {
    double x = dm_need_num(v, "log"), base = dm_need_num(b, "log"), out, lh, ll;
    if (isnan(base)) return ahs_float(base);
    if (base <= 0.0 || base == 1.0) {
        if (x > 0.0 || isnan(x)) {
            AV shown = ahs_to_str(b);
            ahs_fail("`log` needs a base that is positive and not 1, found %s", shown.u.s->data);
        }
        dm_fail_domain("log", x);
    }
    if (base == INFINITY) {
        if (!dm_log_in(x, 0, dm(0.0, 0.0), &out)) dm_fail_domain("log", x);
        return ahs_float(0.0);
    }
    ahs_dd_ln(base, &lh, &ll);
    if (!dm_log_in(x, 1, dm(lh, ll), &out)) dm_fail_domain("log", x);
    return ahs_float(out);
}

AHS_FN AV ahs_f_log2(AV v) {
    double x = dm_need_num(v, "log2"), out;
    if (!dm_log_in(x, 1, dm(AHS_LN2_HI, AHS_LN2_LO), &out)) dm_fail_domain("log2", x);
    return ahs_float(out);
}

AHS_FN AV ahs_f_log10(AV v) {
    double x = dm_need_num(v, "log10"), out;
    if (!dm_log_in(x, 1, AHS_LN10_DD, &out)) dm_fail_domain("log10", x);
    return ahs_float(out);
}

AHS_FN AV ahs_f_hypot(AV xv, AV yv) {
    double x = dm_need_num(xv, "hypot"), y = dm_need_num(yv, "hypot"), a, b, big, up, down;
    double sa, sb, res;
    ADm s;
    if (isinf(x) || isinf(y)) return ahs_float(INFINITY);
    if (isnan(x) || isnan(y)) return ahs_float(NAN);
    a = fabs(x);
    b = fabs(y);
    big = a > b ? a : b;
    if (big == 0.0) return ahs_float(0.0);
    if (big > 1e300) {
        up = ahs_power_of_two(-600);
        down = ahs_power_of_two(600);
    } else if (big < 1e-300) {
        up = ahs_power_of_two(600);
        down = ahs_power_of_two(-600);
    } else {
        up = 1.0;
        down = 1.0;
    }
    sa = a * up;
    sb = b * up;
    s = dm_add(dm_two_prod(sa, sa), dm_two_prod(sb, sb));
    res = dm_round(dm_sqrt(s));
    res = res * down;
    return ahs_float(res);
}
#pragma STDC FP_CONTRACT DEFAULT

/* b ** e for a finite b > 0 and a finite e (stdlib.rs, `general_power`). */
AHS_FN double ahs_general_power(double b, double e) {
    double lh, ll, th, tl, quick;
    volatile double rough;
    if (dm_power_quick(b, e, &quick)) return quick;
    ahs_dd_ln(b, &lh, &ll);
    rough = lh * e;
    if (rough > 710.0) return INFINITY;
    if (rough < -746.0) return 0.0;
    ahs_dd_mul(lh, ll, e, 0.0, &th, &tl);
    return ahs_dd_exp(th, tl);
}

AHS_FN double ahs_float_power(double b, double e) {
    int whole;
    if (e == 0.0) return 1.0;
    if (isnan(b) || isnan(e)) return NAN;
    whole = e == trunc(e);
    if (whole && fabs(e) <= 9007199254740992.0)
        return ahs_whole_power(b, (uint64_t)fabs(e), e < 0.0);
    if (e == 0.5) return b == 0.0 ? 0.0 : sqrt(b);
    if (e == -0.5) return ahs_inverse_sqrt(b);
    if (isfinite(b) && isfinite(e) && b != 0.0) {
        if (b > 0.0) return ahs_general_power(b, e);
        /* A whole exponent this large is even, so the sign of the base drops out. */
        return whole ? ahs_general_power(-b, e) : NAN;
    }
    /* A zero or infinite base, or an infinite exponent: IEEE 754 fixes the result. */
    return pow(b, e);
}

/* `base ** exponent`: exact for two Ints (by squaring, as the interpreter does), a Float
 * otherwise. */
/* `base ** n` for whole numbers past 64 bits (n >= 0), by squaring. */
static AV big_pow(AV base, int64_t n) {
    AV acc = ahs_int(1), sq = ahs_retain(base), t;
    while (n > 0) {
        if (n & 1) {
            t = ahs_big_arith('*', acc, sq);
            ahs_release(acc);
            acc = t;
        }
        n >>= 1;
        if (n > 0) {
            t = ahs_big_arith('*', sq, sq);
            ahs_release(sq);
            sq = t;
        }
    }
    ahs_release(sq);
    return acc;
}
AHS_FN AV ahs_f_pow(AV base, AV exponent) {
    double b, e, result;
    if (__builtin_expect(base.tag == AT_BIG || exponent.tag == AT_BIG, 0) && ahs_py_order) {
        if (exponent.tag == AT_BIG) {
            if (base.tag == AT_INT && (base.u.i == 0 || base.u.i == 1)) return base;
            if (base.tag == AT_INT && base.u.i == -1)
                return ahs_int((exponent.u.g->d[0] & 1) ? -1 : 1);
            if (base.tag == AT_FLOAT || exponent.u.g->neg)
                return ahs_f_pow(ahs_float(base.tag == AT_BIG ? big_to_double(base.u.g) : base.tag == AT_INT ? (double)base.u.i : base.u.f),
                                 ahs_float(big_to_double(exponent.u.g)));
            ahs_fail("OverflowError: exponent too large");
        }
        if (exponent.tag == AT_INT && exponent.u.i >= 0) return big_pow(base, exponent.u.i);
        if (exponent.tag == AT_INT || exponent.tag == AT_FLOAT)
            return ahs_f_pow(ahs_float(big_to_double(base.u.g)), exponent);
    }
    /* Python's `2 ** -1` is 0.5 (stdlib.rs `power`) */
    if (base.tag == AT_INT && exponent.tag == AT_INT && !(ahs_py_order && exponent.u.i < 0)) {
        int64_t acc = 1, sq = base.u.i, n = exponent.u.i;
        if (n < 0)
            ahs_fail("`**` with two Ints needs an exponent of 0 or more; use a Float base for a "
                     "negative power (`2.0 ** -1`)");
        while (n > 0) {
            if ((n & 1) && __builtin_mul_overflow(acc, sq, &acc)) {
                if (ahs_py_order) return big_pow(base, exponent.u.i);
                ahs_fail("Integer overflow");
            }
            n >>= 1;
            if (n > 0 && __builtin_mul_overflow(sq, sq, &sq)) {
                if (ahs_py_order) return big_pow(base, exponent.u.i);
                ahs_fail("Integer overflow");
            }
        }
        return ahs_int(acc);
    }
    if (!(base.tag == AT_INT || base.tag == AT_FLOAT) ||
        !(exponent.tag == AT_INT || exponent.tag == AT_FLOAT))
        ahs_fail("Cannot apply `**` to %s and %s", ahs_type_name(base), ahs_type_name(exponent));
    b = base.tag == AT_INT ? (double)base.u.i : base.u.f;
    e = exponent.tag == AT_INT ? (double)exponent.u.i : exponent.u.f;
    if (b == 0.0 && e < 0.0)
        ahs_fail(ahs_py_order ? "ZeroDivisionError: 0.0 cannot be raised to a negative power"
                              : "Division by zero");
    result = ahs_float_power(b, e);
    if (isnan(result))
        ahs_fail("`**` has no real result for a negative base with a fractional exponent");
    return ahs_float(result);
}

AHS_FN AV ahs_f_counts(AV v) {
    AV items = ahs_iter(v), out = ahs_map_new();
    size_t k, pos;
    for (k = 0; k < items.u.l->len; k++) {
        AV key = ahs_to_str(items.u.l->items[k]);
        if (ahs_map_find(out.u.m, key.u.s, &pos))
            out.u.m->vals[pos].u.i++;
        else
            ahs_map_set(out, key, ahs_int(1));
        ahs_release(key);
    }
    ahs_release(items);
    return out;
}

/* `for a, b in xs:` iterates a map as its [key, value] items. */
AHS_FN AV ahs_f___pairs(AV v) {
    size_t k;
    AV out;
    if (v.tag != AT_MAP) return ahs_retain(v);
    ahs_map_sort(v.u.m);
    out = ahs_list_new(v.u.m->len);
    for (k = 0; k < v.u.m->len; k++) {
        AV pair = ahs_list_new(2);
        pair.u.l->tuple = ahs_py_order;
        ahs_list_push_move(pair, ahs_key_value(v.u.m->keys[k]));
        ahs_list_push_move(pair, ahs_retain(v.u.m->vals[k]));
        ahs_list_push_move(out, pair);
    }
    return out;
}

/* `__flat(xs)`: the lists of a list joined into one (a comprehension with two `for`s). */
AHS_FN AV ahs_f___flat(AV v) {
    AList *parts = ahs_need_list(v, "__flat");
    size_t k, j, n = 0;
    AV out;
    for (k = 0; k < parts->len; k++) {
        if (parts->items[k].tag != AT_LIST)
            ahs_fail("`__flat` expects a List of Lists, found %s", ahs_type_name(parts->items[k]));
        n += parts->items[k].u.l->len;
    }
    out = ahs_list_new(n);
    for (k = 0; k < parts->len; k++) {
        AList *in = parts->items[k].u.l;
        for (j = 0; j < in->len; j++) ahs_list_push_move(out, ahs_retain(in->items[j]));
    }
    return out;
}

/* `__tally(xs)`: the items of a list, the characters of a text or the keys of a map counted
   into a new map, in the order they first come; each item is its own key (`Counter(xs)`). */
AHS_FN AV ahs_f___tally(AV v) {
    AV items = ahs_iter(v), out = ahs_map_new();
    size_t k, pos;
    for (k = 0; k < items.u.l->len; k++) {
        AV key = ahs_key_owned(items.u.l->items[k]);
        if (ahs_map_find(out.u.m, key.u.s, &pos))
            out.u.m->vals[pos].u.i++;
        else
            ahs_map_set(out, key, ahs_int(1));
        ahs_release(key);
    }
    ahs_release(items);
    return out;
}

/* `type(x)`: the model name of a record, otherwise the type name. */
AHS_FN AV ahs_f_type(AV v) {
    const char *name = v.tag == AT_MODEL ? v.u.d->name : ahs_type_name(v);
    return ahs_str_new(name, strlen(name));
}

/* `__int_list(x)`: whether x is a list whose items are all whole numbers (the entry test of a
   function with guarded proved lines). */
AHS_FN AV ahs_f_int_list(AV v) {
    size_t k;
    if (v.tag != AT_LIST) return ahs_bool(false);
    for (k = 0; k < v.u.l->len; k++)
        if (v.u.l->items[k].tag != AT_INT) return ahs_bool(false);
    return ahs_bool(true);
}

AHS_FN AV ahs_f_even(AV v) {
    if (v.tag != AT_INT) ahs_fail("`even` expects an Int, found %s", ahs_type_name(v));
    return ahs_bool(v.u.i % 2 == 0);
}

AHS_FN AV ahs_f_odd(AV v) {
    if (v.tag != AT_INT) ahs_fail("`odd` expects an Int, found %s", ahs_type_name(v));
    return ahs_bool(v.u.i % 2 != 0);
}

AHS_FN AV ahs_f_digits(AV v) {
    char buf[24];
    size_t k, n;
    uint64_t u;
    AV out;
    if (v.tag != AT_INT) ahs_fail("`digits` expects an Int, found %s", ahs_type_name(v));
    u = v.u.i < 0 ? (uint64_t)0 - (uint64_t)v.u.i : (uint64_t)v.u.i;
    n = (size_t)snprintf(buf, sizeof buf, "%llu", (unsigned long long)u);
    out = ahs_list_new(n);
    for (k = 0; k < n; k++) ahs_list_push_move(out, ahs_int(buf[k] - '0'));
    return out;
}

/* One CSV cell: `-?digits` that fits an Int becomes an Int, `-?digits.digits` a Float, any
 * other text (and every quoted cell) a String. */
static AV ahs_csv_cell(const char *p, size_t n, int quoted) {
    size_t k = 0, dot = 0, digits_before = 0, digits_after = 0;
    int seen_dot = 0, ok = 1;
    if (quoted || n == 0) return ahs_str_new(p, n);
    if (p[0] == '-') k = 1;
    for (; k < n && ok; k++) {
        if (p[k] >= '0' && p[k] <= '9') {
            if (seen_dot)
                digits_after++;
            else
                digits_before++;
        } else if (p[k] == '.' && !seen_dot) {
            seen_dot = 1;
            dot = k;
        } else {
            ok = 0;
        }
    }
    (void)dot;
    if (ok && digits_before > 0 && (!seen_dot || digits_after > 0)) {
        char *tmp = (char *)ahs_alloc(n + 1);
        AV out;
        memcpy(tmp, p, n);
        tmp[n] = 0;
        if (!seen_dot) {
            char *end;
            long long x;
            errno = 0;
            x = strtoll(tmp, &end, 10);
            if (errno == 0 && *end == 0) {
                free(tmp);
                return ahs_int((int64_t)x);
            }
            free(tmp);
            return ahs_str_new(p, n);
        }
        out = ahs_float(strtod(tmp, NULL));
        free(tmp);
        return out;
    }
    return ahs_str_new(p, n);
}

/* Splits one CSV line into a list of [cell, quoted] pairs (cells as Strings). */
static AV ahs_csv_split(const char *p, size_t n, size_t row) {
    AV cells = ahs_list_new(4);
    size_t k = 0;
    char *buf = (char *)ahs_alloc(n + 1);
    while (1) {
        size_t len = 0;
        int quoted = k < n && p[k] == '"';
        AV pair;
        if (quoted) {
            k++;
            while (1) {
                if (k >= n) {
                    free(buf);
                    ahs_fail("`csv`: unterminated quote on line %zu", row);
                }
                if (p[k] == '"' && k + 1 < n && p[k + 1] == '"') {
                    buf[len++] = '"';
                    k += 2;
                } else if (p[k] == '"') {
                    k++;
                    break;
                } else {
                    buf[len++] = p[k++];
                }
            }
            if (k < n && p[k] != ',') {
                free(buf);
                ahs_fail("`csv`: text after a closing quote on line %zu", row);
            }
        } else {
            while (k < n && p[k] != ',') buf[len++] = p[k++];
        }
        pair = ahs_list_new(2);
        ahs_list_push_move(pair, ahs_str_new(buf, len));
        ahs_list_push_move(pair, ahs_bool(quoted != 0));
        ahs_list_push_move(cells, pair);
        if (k >= n) break;
        k++; /* the comma */
    }
    free(buf);
    return cells;
}

AHS_FN AV ahs_f_csv(AV v) {
    AStr *s = ahs_need_str(v, "csv");
    AV header = ahs_unit(), rows = ahs_list_new(4);
    size_t k = 0, line_no = 0, c, j;
    while (k < s->len) {
        const char *nl = memchr(s->data + k, '\n', s->len - k);
        size_t end = nl ? (size_t)(nl - s->data) : s->len, stop = end;
        if (stop > k && s->data[stop - 1] == '\r') stop--;
        line_no++;
        if (stop > k) {
            AV cells = ahs_csv_split(s->data + k, stop - k, line_no);
            AList *cl = cells.u.l;
            if (header.tag == AT_UNIT) {
                for (c = 0; c < cl->len; c++)
                    for (j = 0; j < c; j++)
                        if (!ahs_str_cmp(cl->items[c].u.l->items[0].u.s, cl->items[j].u.l->items[0].u.s))
                            ahs_fail("`csv`: column `%s` appears twice", cl->items[c].u.l->items[0].u.s->data);
                header = cells;
            } else {
                AV row;
                if (cl->len != header.u.l->len)
                    ahs_fail("`csv`: line %zu has %zu cells, the header has %zu", line_no, cl->len,
                             header.u.l->len);
                row = ahs_map_new();
                for (c = 0; c < cl->len; c++) {
                    AStr *cell = cl->items[c].u.l->items[0].u.s;
                    AV val = ahs_csv_cell(cell->data, cell->len, cl->items[c].u.l->items[1].u.b);
                    ahs_map_set(row, header.u.l->items[c].u.l->items[0], val);
                    ahs_release(val);
                }
                ahs_list_push_move(rows, row);
                ahs_release(cells);
            }
        }
        k = nl ? end + 1 : s->len;
    }
    ahs_release(header);
    return rows;
}

AHS_FN AV ahs_f_matmul(AV a, AV b) {
    AList *left, *right;
    size_t i, j, k, inner, cols;
    AV out;
    if (a.tag != AT_LIST) ahs_fail("`matmul`: the left matrix must be a List of rows, found %s", ahs_type_name(a));
    if (b.tag != AT_LIST) ahs_fail("`matmul`: the right matrix must be a List of rows, found %s", ahs_type_name(b));
    left = a.u.l;
    right = b.u.l;
    for (i = 0; i < left->len; i++)
        if (left->items[i].tag != AT_LIST)
            ahs_fail("`matmul`: a row of the left matrix is a %s, not a List", ahs_type_name(left->items[i]));
    for (i = 0; i < right->len; i++)
        if (right->items[i].tag != AT_LIST)
            ahs_fail("`matmul`: a row of the right matrix is a %s, not a List", ahs_type_name(right->items[i]));
    inner = right->len;
    cols = inner ? right->items[0].u.l->len : 0;
    for (i = 0; i < inner; i++)
        if (right->items[i].u.l->len != cols) ahs_fail("`matmul`: the rows of the right matrix differ in length");
    if (cols && left->len > AHS_MAX_BUILT / cols)
        ahs_fail("`matmul` would build %zu elements (limit %zu)", left->len * cols, AHS_MAX_BUILT);
    out = ahs_list_new(left->len);
    for (i = 0; i < left->len; i++) {
        AList *row = left->items[i].u.l;
        AV cells;
        if (row->len != inner)
            ahs_fail("`matmul`: a left row has %zu values but the right matrix has %zu rows", row->len, inner);
        cells = ahs_list_new(cols);
        for (j = 0; j < cols; j++) {
            AV acc = ahs_int(0);
            for (k = 0; k < inner; k++) {
                AV product = ahs_arith('*', row->items[k], right->items[k].u.l->items[j]);
                if (k == 0) {
                    ahs_release(acc);
                    acc = product;
                } else {
                    AV next = ahs_arith('+', acc, product);
                    ahs_release(acc);
                    ahs_release(product);
                    acc = next;
                }
            }
            ahs_list_push_move(cells, acc);
        }
        ahs_list_push_move(out, cells);
    }
    return out;
}

AHS_FN AV ahs_f_zip(AV a, AV b) {
    AV l = ahs_iter(a), r = ahs_iter(b), out;
    size_t k, n = l.u.l->len < r.u.l->len ? l.u.l->len : r.u.l->len;
    out = ahs_list_new(n);
    for (k = 0; k < n; k++) {
        AV pair = ahs_list_new(2);
        pair.u.l->tuple = ahs_py_order;
        ahs_list_push_move(pair, ahs_retain(l.u.l->items[k]));
        ahs_list_push_move(pair, ahs_retain(r.u.l->items[k]));
        ahs_list_push_move(out, pair);
    }
    ahs_release(l);
    ahs_release(r);
    return out;
}

AHS_FN AV ahs_f_enumerate(AV a) {
    AV items = ahs_iter(a), out = ahs_list_new(items.u.l->len);
    size_t k;
    for (k = 0; k < items.u.l->len; k++) {
        AV pair = ahs_list_new(2);
        pair.u.l->tuple = ahs_py_order;
        ahs_list_push_move(pair, ahs_int((int64_t)k));
        ahs_list_push_move(pair, ahs_retain(items.u.l->items[k]));
        ahs_list_push_move(out, pair);
    }
    ahs_release(items);
    return out;
}

/* A broken contract line (`requires` / `ensures`): the head of the message, then the names
   the condition reads with their values, each cut to 60 characters as `stdlib::brief` does.
   No handler takes it (`error::contract_message`). */
AHS_FN AV ahs_f_contract(AV head, AV line, AV names, AV values) {
    SB b = {NULL, 0, 0};
    size_t k;
    (void)line;
    sb_put_value(&b, head, 0);
    if (names.tag == AT_LIST && values.tag == AT_LIST) {
        for (k = 0; k < names.u.l->len && k < values.u.l->len; k++) {
            SB v = {NULL, 0, 0};
            size_t i, chars = 0, cut = 0;
            sb_puts(&b, k == 0 ? "; here " : ", ");
            sb_put_value(&b, names.u.l->items[k], 0);
            sb_puts(&b, " = ");
            sb_put_value(&v, values.u.l->items[k], 1);
            for (i = 0; i < v.len; i++) {
                if (((unsigned char)v.p[i] & 0xC0) == 0x80) continue;
                if (chars == 57) cut = i;
                chars++;
            }
            if (chars > 60) {
                sb_put(&b, v.p, cut);
                sb_puts(&b, "...");
            } else {
                sb_put(&b, v.p, v.len);
            }
            free(v.p);
        }
    }
    sb_putc(&b, '\0');
    ahs_fatal(b.p);
}

AHS_FN AV ahs_f_any_all(AV a, int is_all) {
    AV items = ahs_iter(a);
    size_t k;
    int result = is_all;
    for (k = 0; k < items.u.l->len; k++) {
        AV it = items.u.l->items[k];
        int truth;
        if (!ahs_has_truth(it)) {
            ahs_fail("`%s` expects elements usable as conditions (Bool, number, String, List or "
                     "Map), found %s",
                     is_all ? "all" : "any", ahs_type_name(it));
        }
        truth = ahs_truth(it);
        if (truth != result) {
            result = truth;
            break;
        }
    }
    ahs_release(items);
    return ahs_bool(result);
}

AHS_FN AV ahs_f_abs(AV v) {
    if (v.tag == AT_BIG || (ahs_py_order && v.tag == AT_INT && v.u.i == INT64_MIN))
        return ahs_whole_sign(v) < 0 ? big_addsub(ahs_int(0), v, 1) : ahs_retain(v);
    if (v.tag == AT_INT) {
        if (v.u.i == INT64_MIN) ahs_fail("Integer overflow in `abs`");
        return ahs_int(v.u.i < 0 ? -v.u.i : v.u.i);
    }
    if (v.tag == AT_FLOAT) return ahs_float(fabs(v.u.f));
    if (v.tag == AT_BOOL && ahs_py_order) return ahs_int(v.u.b ? 1 : 0);
    if (v.tag == AT_QTY) return ahs_qty(fabs(v.u.q->raw), v.u.q->dim, v.u.q->label);
    ahs_fail("`abs` expects numeric or quantity value, found %s", ahs_type_name(v));
}

AHS_FN AV ahs_f_min_max2(AV a, AV b, int is_min) {
    int a_lt_b = ahs_truth(ahs_cmp(AHS_LT, a, b));
    return ahs_retain((is_min && a_lt_b) || (!is_min && !a_lt_b) ? a : b);
}

AHS_FN AV ahs_f_min_max1(AV v, int is_min) {
    const char *what = is_min ? "min" : "max";
    AList *l;
    size_t k, best = 0;
    if (ahs_py_order && v.tag == AT_MAP) {
        AV keys = ahs_iter(v), found = ahs_f_min_max1(keys, is_min);
        ahs_release(keys);
        return found;
    }
    if (ahs_py_order && v.tag == AT_STR) {
        /* Python's `min("hello")`: the characters. */
        AV chars = ahs_iter(v), found;
        if (!chars.u.l->len) ahs_fail("ValueError: %s() arg is an empty sequence", what);
        found = ahs_f_min_max1(chars, is_min);
        ahs_release(chars);
        return found;
    }
    if (v.tag != AT_LIST) ahs_fail("`%s` with one argument expects a List, found %s", what, ahs_type_name(v));
    l = v.u.l;
    ahs_check_orderable(l->items, l->len, what);
    if (!l->len) ahs_fail("`%s` of an empty list", what);
    for (k = 1; k < l->len; k++) {
        int c = ahs_total_order(l->items[k], l->items[best]);
        if ((is_min && c < 0) || (!is_min && c > 0)) best = k;
    }
    return ahs_retain(l->items[best]);
}

AHS_FN AV ahs_f_unpack(AV v, int64_t want) {
    /* Python's `for k, v in ["ab", "cd"]`: a text of as many characters as names. */
    if (v.tag == AT_STR) {
        int64_t n = (int64_t)ahs_str_chars(v.u.s);
        if (n == want) return ahs_iter(v);
        if (n < want)
            ahs_fail("ValueError: not enough values to unpack (expected %lld, got %lld)", (long long)want, (long long)n);
        ahs_fail("ValueError: too many values to unpack (expected %lld)", (long long)want);
    }
    if (v.tag != AT_LIST) ahs_fail("Cannot unpack a %s value into %lld names", ahs_type_name(v), (long long)want);
    if ((int64_t)v.u.l->len != want)
        ahs_fail("Cannot unpack a list of %zu element(s) into %lld names", v.u.l->len, (long long)want);
    return ahs_retain(v);
}

/* ---------------------------------------------------------------- JSON */

static void ahs_json_str(SB *b, const char *p, size_t n) {
    size_t k;
    char tmp[8];
    sb_putc(b, '"');
    for (k = 0; k < n; k++) {
        unsigned char c = (unsigned char)p[k];
        switch (c) {
        case '"':
            sb_puts(b, "\\\"");
            break;
        case '\\':
            sb_puts(b, "\\\\");
            break;
        case '\n':
            sb_puts(b, "\\n");
            break;
        case '\r':
            sb_puts(b, "\\r");
            break;
        case '\t':
            sb_puts(b, "\\t");
            break;
        case '\b':
            sb_puts(b, "\\b");
            break;
        case '\f':
            sb_puts(b, "\\f");
            break;
        default:
            if (c < 0x20) {
                snprintf(tmp, sizeof tmp, "\\u%04x", c);
                sb_puts(b, tmp);
            } else {
                sb_putc(b, (char)c);
            }
        }
    }
    sb_putc(b, '"');
}

static void ahs_json_put(SB *b, AV v) {
    size_t k;
    char tmp[32];
    switch (v.tag) {
    case AT_UNIT:
        sb_puts(b, "null");
        break;
    case AT_INT:
        snprintf(tmp, sizeof tmp, "%lld", (long long)v.u.i);
        sb_puts(b, tmp);
        break;
    case AT_BIG:
        sb_put_big(b, v.u.g);
        break;
    case AT_FLOAT:
        if (!isfinite(v.u.f)) ahs_fail("Cannot encode non-finite float to JSON");
        sb_put_json_float(b, v.u.f);
        break;
    case AT_BOOL:
        sb_puts(b, v.u.b ? "true" : "false");
        break;
    case AT_STR:
        ahs_json_str(b, v.u.s->data, v.u.s->len);
        break;
    case AT_LIST:
        sb_putc(b, '[');
        for (k = 0; k < v.u.l->len; k++) {
            if (k) sb_putc(b, ',');
            ahs_json_put(b, v.u.l->items[k]);
        }
        sb_putc(b, ']');
        break;
    case AT_MAP:
        ahs_map_sort(v.u.m);
        sb_putc(b, '{');
        for (k = 0; k < v.u.m->len; k++) {
            if (k) sb_putc(b, ',');
            if (ahs_key_plain(v.u.m->keys[k].u.s)) {
                ahs_json_str(b, v.u.m->keys[k].u.s->data, v.u.m->keys[k].u.s->len);
            } else {
                SB t;
                AV key = ahs_key_value(v.u.m->keys[k]), text;
                sb_init(&t);
                sb_put_value(&t, key, 0);
                text = sb_finish(&t);
                ahs_json_str(b, text.u.s->data, text.u.s->len);
                ahs_release(text);
                ahs_release(key);
            }
            sb_putc(b, ':');
            ahs_json_put(b, v.u.m->vals[k]);
        }
        sb_putc(b, '}');
        break;
    case AT_MODEL:
        sb_putc(b, '{');
        for (k = 0; k < v.u.d->n; k++) {
            if (k) sb_putc(b, ',');
            ahs_json_str(b, v.u.d->names[k], strlen(v.u.d->names[k]));
            sb_putc(b, ':');
            ahs_json_put(b, v.u.d->vals[k]);
        }
        sb_putc(b, '}');
        break;
    case AT_QTY:
        if (!isfinite(v.u.q->raw)) ahs_fail("Cannot encode non-finite quantity to JSON");
        sb_puts(b, "{\"unit\":");
        ahs_json_str(b, v.u.q->label, strlen(v.u.q->label));
        sb_puts(b, ",\"value\":");
        ahs_json_put(b, ahs_float(v.u.q->raw));
        sb_putc(b, '}');
        break;
    }
}

AHS_FN AV ahs_f_json_encode(AV v) {
    SB b = {NULL, 0, 0};
    ahs_json_put(&b, v);
    return sb_finish(&b);
}

typedef struct {
    const char *p;
    size_t n, k;
    int depth;
    /* json_decode_exact: refuse what json_decode would read with a loss (json_numbers.rs). */
    int exact;
    /* The string being read, freed if decoding fails inside a `try`. */
    SB *sb;
} JP;

static void jp_drop_scratch(JP *j) {
    if (j->sb) {
        free(j->sb->p);
        j->sb = NULL;
    }
}
static AHS_NORETURN void jp_fail(JP *j) {
    jp_drop_scratch(j);
    ahs_fail("JSON decoding failed at byte %zu", j->k);
}
/* Containers and keys under construction are rooted, so an error a `try` catches releases
   them; on success the root is dropped and the value is handed on. */
static void jp_unroot_keep(AV *slot) {
    if (!ahs_roots_len || ahs_roots[ahs_roots_len - 1] != slot)
        ahs_fatal("internal error: unbalanced value roots");
    ahs_roots_len--;
}
static void jp_ws(JP *j) {
    while (j->k < j->n && (j->p[j->k] == ' ' || j->p[j->k] == '\t' || j->p[j->k] == '\n' ||
                           j->p[j->k] == '\r'))
        j->k++;
}
static int jp_lit(JP *j, const char *w) {
    size_t n = strlen(w);
    if (j->k + n <= j->n && !memcmp(j->p + j->k, w, n)) {
        j->k += n;
        return 1;
    }
    return 0;
}
static unsigned jp_hex4(JP *j) {
    unsigned v = 0;
    int i;
    if (j->k + 4 > j->n) jp_fail(j);
    for (i = 0; i < 4; i++) {
        char c = j->p[j->k++];
        v <<= 4;
        if (c >= '0' && c <= '9')
            v |= (unsigned)(c - '0');
        else if (c >= 'a' && c <= 'f')
            v |= (unsigned)(c - 'a' + 10);
        else if (c >= 'A' && c <= 'F')
            v |= (unsigned)(c - 'A' + 10);
        else
            jp_fail(j);
    }
    return v;
}
static AV jp_string(JP *j) {
    SB b = {NULL, 0, 0};
    j->sb = &b;
    j->k++; /* opening quote */
    while (1) {
        char c;
        if (j->k >= j->n) jp_fail(j);
        c = j->p[j->k++];
        if (c == '"') break;
        if ((unsigned char)c < 0x20) jp_fail(j);
        if (c != '\\') {
            sb_putc(&b, c);
            continue;
        }
        if (j->k >= j->n) jp_fail(j);
        c = j->p[j->k++];
        switch (c) {
        case '"':
        case '\\':
        case '/':
            sb_putc(&b, c);
            break;
        case 'n':
            sb_putc(&b, '\n');
            break;
        case 't':
            sb_putc(&b, '\t');
            break;
        case 'r':
            sb_putc(&b, '\r');
            break;
        case 'b':
            sb_putc(&b, '\b');
            break;
        case 'f':
            sb_putc(&b, '\f');
            break;
        case 'u': {
            uint32_t cp = jp_hex4(j);
            if (cp >= 0xD800 && cp < 0xDC00) {
                uint32_t lo;
                if (!jp_lit(j, "\\u")) jp_fail(j);
                lo = jp_hex4(j);
                if (lo < 0xDC00 || lo > 0xDFFF) jp_fail(j);
                cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
            } else if (cp >= 0xDC00 && cp <= 0xDFFF) {
                jp_fail(j);
            }
            sb_put_cp(&b, cp);
            break;
        }
        default:
            jp_fail(j);
        }
    }
    j->sb = NULL;
    return sb_finish(&b);
}
static int jp_digit(JP *j) { return j->k < j->n && j->p[j->k] >= '0' && j->p[j->k] <= '9'; }

/* RFC 8259 number: -? (0 | [1-9][0-9]*) (. [0-9]+)? ([eE] [+-]? [0-9]+)?. Integers that fit
   in Int stay Int (like serde_json); everything else is a finite Float or an error. */
static AV jp_number(JP *j) {
    size_t s = j->k, len;
    int is_float = 0;
    char *buf, *end;
    AV out;
    if (j->k < j->n && j->p[j->k] == '-') j->k++;
    if (!jp_digit(j)) jp_fail(j);
    if (j->p[j->k] == '0') {
        j->k++;
        if (jp_digit(j)) jp_fail(j); /* leading zero */
    } else {
        while (jp_digit(j)) j->k++;
    }
    if (j->k < j->n && j->p[j->k] == '.') {
        is_float = 1;
        j->k++;
        if (!jp_digit(j)) jp_fail(j);
        while (jp_digit(j)) j->k++;
    }
    if (j->k < j->n && (j->p[j->k] == 'e' || j->p[j->k] == 'E')) {
        is_float = 1;
        j->k++;
        if (j->k < j->n && (j->p[j->k] == '+' || j->p[j->k] == '-')) j->k++;
        if (!jp_digit(j)) jp_fail(j);
        while (jp_digit(j)) j->k++;
    }
    len = j->k - s;
    buf = (char *)ahs_alloc(len + 1);
    memcpy(buf, j->p + s, len);
    buf[len] = '\0';
    if (!is_float) {
        long long v;
        errno = 0;
        v = strtoll(buf, &end, 10);
        if (end == buf + len && errno != ERANGE) {
            int neg_zero = v == 0 && buf[0] == '-';
            free(buf);
            /* serde_json reads `-0` as the float -0.0. */
            return neg_zero ? ahs_float(-0.0) : ahs_int((int64_t)v);
        }
        if (j->exact) {
            free(buf);
            ahs_fail("JSON integer out of Int range at byte %zu", s);
        }
    }
    errno = 0;
    {
        double f = strtod(buf, &end);
        int bad = end != buf + len || !isfinite(f);
        int lost = 0;
        if (j->exact && f == 0.0) {
            size_t q;
            for (q = 0; q < len && buf[q] != 'e' && buf[q] != 'E'; q++)
                if (buf[q] >= '1' && buf[q] <= '9') lost = 1;
        }
        free(buf);
        if (bad) {
            j->k = s;
            ahs_fail("JSON number out of range at byte %zu", s);
        }
        if (lost) ahs_fail("JSON number underflows to zero at byte %zu", s);
        out = ahs_float(f);
    }
    return out;
}

static AV jp_value(JP *j) {
    jp_ws(j);
    if (j->k >= j->n) jp_fail(j);
    if (++j->depth > 128) ahs_fail("JSON nesting too deep");
    switch (j->p[j->k]) {
    case '{': {
        AV m = ahs_map_new();
        ahs_root(&m);
        j->k++;
        jp_ws(j);
        if (j->k < j->n && j->p[j->k] == '}') {
            j->k++;
            j->depth--;
            jp_unroot_keep(&m);
            return m;
        }
        while (1) {
            AV key = ahs_unit(), val;
            size_t key_at;
            jp_ws(j);
            if (j->k >= j->n || j->p[j->k] != '"') jp_fail(j);
            key_at = j->k;
            ahs_root(&key);
            key = jp_string(j);
            if (j->exact) {
                size_t pos;
                if (ahs_map_find(m.u.m, key.u.s, &pos))
                    ahs_fail("Duplicate JSON key `%.*s` at byte %zu", (int)key.u.s->len,
                             key.u.s->data, key_at);
            }
            jp_ws(j);
            if (j->k >= j->n || j->p[j->k] != ':') jp_fail(j);
            j->k++;
            val = jp_value(j);
            ahs_map_set(m, key, val);
            jp_unroot_keep(&key);
            ahs_release(key);
            ahs_release(val);
            jp_ws(j);
            if (j->k < j->n && j->p[j->k] == ',') {
                j->k++;
                continue;
            }
            if (j->k < j->n && j->p[j->k] == '}') {
                j->k++;
                break;
            }
            jp_fail(j);
        }
        j->depth--;
        jp_unroot_keep(&m);
        return m;
    }
    case '[': {
        AV l = ahs_list_new(4);
        ahs_root(&l);
        j->k++;
        jp_ws(j);
        if (j->k < j->n && j->p[j->k] == ']') {
            j->k++;
            j->depth--;
            jp_unroot_keep(&l);
            return l;
        }
        while (1) {
            ahs_list_push_move(l, jp_value(j));
            jp_ws(j);
            if (j->k < j->n && j->p[j->k] == ',') {
                j->k++;
                continue;
            }
            if (j->k < j->n && j->p[j->k] == ']') {
                j->k++;
                break;
            }
            jp_fail(j);
        }
        j->depth--;
        jp_unroot_keep(&l);
        return l;
    }
    case '"':
        j->depth--;
        return jp_string(j);
    default:
        j->depth--;
        if (jp_lit(j, "true")) return ahs_bool(true);
        if (jp_lit(j, "false")) return ahs_bool(false);
        if (jp_lit(j, "null")) return ahs_unit();
        return jp_number(j);
    }
}

static AV ahs_json_decode_with(AV v, const char *name, int exact) {
    JP j;
    AV out;
    AStr *s = ahs_need_str(v, name);
    j.p = s->data;
    j.n = s->len;
    j.k = 0;
    j.depth = 0;
    j.exact = exact;
    j.sb = NULL;
    out = jp_value(&j);
    jp_ws(&j);
    if (j.k != j.n) {
        ahs_root(&out);
        jp_fail(&j);
    }
    return out;
}

AHS_FN AV ahs_f_json_decode(AV v) { return ahs_json_decode_with(v, "json_decode", 0); }
AHS_FN AV ahs_f_json_decode_exact(AV v) {
    return ahs_json_decode_with(v, "json_decode_exact", 1);
}

/* ---------------------------------------------------------------- case mapping */

static const uint32_t *ahs_case_lookup(const uint32_t (*tab)[4], size_t n, uint32_t c) {
    size_t lo = 0, hi = n;
    while (lo < hi) {
        size_t mid = lo + (hi - lo) / 2;
        if (tab[mid][0] == c) return tab[mid] + 1;
        if (tab[mid][0] < c)
            lo = mid + 1;
        else
            hi = mid;
    }
    return NULL;
}

static int ahs_in_ranges(const uint32_t (*tab)[2], size_t n, uint32_t c) {
    size_t lo = 0, hi = n;
    while (lo < hi) {
        size_t mid = lo + (hi - lo) / 2;
        if (tab[mid][1] < c)
            lo = mid + 1;
        else if (tab[mid][0] > c)
            hi = mid;
        else
            return 1;
    }
    return 0;
}

/* Previous / next character start in UTF-8 text. */
static size_t ahs_utf8_prev(const char *p, size_t k) {
    do k--;
    while (k > 0 && ((unsigned char)p[k] & 0xC0) == 0x80);
    return k;
}

/* Final-sigma context: the first non-ignorable character in the given direction is cased. */
static int ahs_ignorable_then_cased(const AStr *s, size_t k, int forward) {
    int cl;
    uint32_t cp;
    while (forward ? k < s->len : k > 0) {
        if (!forward) k = ahs_utf8_prev(s->data, k);
        cp = utf8_decode(s->data + k, &cl);
        if (!ahs_in_ranges(ahs_ignorable_tab, ahs_ignorable_tab_n, cp))
            return ahs_in_ranges(ahs_cased_tab, ahs_cased_tab_n, cp);
        if (forward) k += (size_t)cl;
    }
    return 0;
}

/* Full Unicode case mapping from the tables shared with the interpreter (case_map.rs). */
static AV ahs_case_map(AStr *s, int upper) {
    SB b = {NULL, 0, 0};
    size_t k = 0;
    /* A text of ASCII bytes alone maps byte by byte (the tables map only A-Z and a-z among
       them, to each other), into a text of the same length. */
    for (k = 0; k < s->len && (unsigned char)s->data[k] < 0x80; k++) {
    }
    if (k == s->len) {
        AV out = ahs_str_new(s->data, s->len);
        char *d = out.u.s->data;
        if (upper) {
            for (k = 0; k < s->len; k++)
                if (d[k] >= 'a' && d[k] <= 'z') d[k] = (char)(d[k] - 32);
        } else {
            for (k = 0; k < s->len; k++)
                if (d[k] >= 'A' && d[k] <= 'Z') d[k] = (char)(d[k] + 32);
        }
        return out;
    }
    k = 0;
    while (k < s->len) {
        int cl, i;
        uint32_t cp;
        if ((unsigned char)s->data[k] < 0x80) {
            char c = s->data[k];
            if (upper && c >= 'a' && c <= 'z') c = (char)(c - 32);
            if (!upper && c >= 'A' && c <= 'Z') c = (char)(c + 32);
            sb_putc(&b, c);
            k++;
            continue;
        }
        cp = utf8_decode(s->data + k, &cl);
        if (!upper && cp == 0x3A3) {
            int final = ahs_ignorable_then_cased(s, k, 0) &&
                        !ahs_ignorable_then_cased(s, k + (size_t)cl, 1);
            sb_put_cp(&b, final ? 0x3C2 : 0x3C3);
        } else {
            const uint32_t *m = upper ? ahs_case_lookup(ahs_upper_tab, ahs_upper_tab_n, cp)
                                      : ahs_case_lookup(ahs_lower_tab, ahs_lower_tab_n, cp);
            if (!m)
                sb_put_cp(&b, cp);
            else
                for (i = 0; i < 3 && m[i]; i++) sb_put_cp(&b, m[i]);
        }
        k += (size_t)cl;
    }
    return sb_finish(&b);
}

/* ---------------------------------------------------------------- Python's re (pyre.rs) */
/* Python's pattern syntax matched by backtracking over the characters of a text, as the
   interpreter does it (pyre.rs, docs/DESIGN_V34.md), with the same errors and the same match
   maps: `__re_match__`, `string`, `spans` (start and end of each group, one after the other)
   and `names`. */
#define RX_IGNORECASE 2
#define RX_MULTILINE 8
#define RX_DOTALL 16
#define RX_VERBOSE 64
#define RX_STEP_LIMIT 200000000ULL
#define RX_SIZE_LIMIT 200000

enum { RXI_RANGE, RXI_DIGIT, RXI_WORD, RXI_SPACE };
typedef struct {
    uint8_t kind, neg;
    uint32_t lo, hi;
} RxItem;
typedef struct {
    RxItem *items;
    size_t n;
    int negated;
    uint64_t ascii[2], ascii_ic[2];
} RxClass;

enum { RXA_LINE_START, RXA_LINE_END, RXA_TEXT_START, RXA_TEXT_END, RXA_BOUNDARY, RXA_NOT_BOUNDARY };
enum { RN_CHAR, RN_ANY, RN_CLASS, RN_ASSERT, RN_GROUP, RN_CONCAT, RN_ALT, RN_REPEAT, RN_BACKREF, RN_LOOK };
typedef struct RxNode {
    int kind;
    uint32_t ch;
    RxClass *cls;
    int which;            /* assert kind; group index (-1 none); back reference */
    struct RxNode **kids; /* group/repeat/look: kids[0]; concat/alt: all */
    size_t nkids;
    uint32_t min;
    long max; /* -1: no limit */
    int greedy, ahead, negated;
} RxNode;

enum { RI_CHAR, RI_ANY, RI_CLASS, RI_ASSERT, RI_SPLIT, RI_JMP, RI_SAVE, RI_BACKREF, RI_MARK, RI_CHECK, RI_LOOK, RI_MATCH };
typedef struct {
    uint8_t op, ahead, negated;
    uint32_t ch;
    size_t a, b;
    RxClass *cls;
} RxInst;
typedef struct {
    RxInst *code;
    size_t len, cap;
} RxProg;

typedef struct {
    char *name;
    size_t len, index;
} RxName;

typedef struct Rx {
    RxProg *progs;
    size_t nprogs, cap_progs;
    size_t groups; /* counting the whole match as group 0 */
    RxName *names;
    size_t nnames;
    int64_t flags;
    size_t registers;
    RxInst *first; /* what a match's first character must fit, or NULL */
    size_t nfirst;
    int has_first;
    AV names_value;
    void **allocs; /* everything this pattern holds, freed together */
    size_t nallocs, cap_allocs;
    AV source;     /* the pattern's text */
    int64_t key_flags;
} Rx;

static void *rx_alloc(Rx *re, size_t size) {
    void *p = calloc(1, size ? size : 1);
    if (!p) ahs_fatal("out of memory");
    if (re->nallocs == re->cap_allocs) {
        re->cap_allocs = re->cap_allocs ? re->cap_allocs * 2 : 16;
        re->allocs = (void **)realloc(re->allocs, sizeof(void *) * re->cap_allocs);
        if (!re->allocs) ahs_fatal("out of memory");
    }
    re->allocs[re->nallocs++] = p;
    return p;
}

static void rx_free(Rx *re) {
    size_t k;
    if (!re) return;
    for (k = 0; k < re->nallocs; k++) free(re->allocs[k]);
    free(re->allocs);
    for (k = 0; k < re->nprogs; k++) free(re->progs[k].code);
    free(re->progs);
    free(re->first);
    if (re->names_value.tag == AT_MAP) ahs_release(re->names_value);
    if (re->source.tag == AT_STR) ahs_release(re->source);
    free(re);
}

/* ---- characters */

static uint32_t rx_fold(uint32_t c) {
    const uint32_t *m;
    if (c < 128) return (c >= 'A' && c <= 'Z') ? c + 32 : c;
    m = ahs_case_lookup(ahs_lower_tab, ahs_lower_tab_n, c);
    return m ? m[0] : c;
}

static uint32_t rx_upper(uint32_t c) {
    const uint32_t *m;
    if (c < 128) return (c >= 'a' && c <= 'z') ? c - 32 : c;
    m = ahs_case_lookup(ahs_upper_tab, ahs_upper_tab_n, c);
    return m ? m[0] : c;
}

static int rx_is_word(uint32_t c) {
    if (c < 128)
        return (c >= '0' && c <= '9') || (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || c == '_';
    return ahs_in_ranges(ahs_alnum_tab, ahs_alnum_tab_n, c);
}

static int rx_is_space(uint32_t c) {
    return c == ' ' || (c >= 9 && c <= 13) || c == 0x85 || c == 0xA0 || c == 0x1680 ||
           (c >= 0x2000 && c <= 0x200A) || c == 0x2028 || c == 0x2029 || c == 0x202F ||
           c == 0x205F || c == 0x3000;
}

static int rx_class_one(const RxClass *cl, uint32_t c) {
    size_t k;
    for (k = 0; k < cl->n; k++) {
        const RxItem *it = &cl->items[k];
        switch (it->kind) {
        case RXI_RANGE:
            if (it->lo <= c && c <= it->hi) return 1;
            break;
        case RXI_DIGIT:
            if ((c >= '0' && c <= '9') != it->neg) return 1;
            break;
        case RXI_WORD:
            if (rx_is_word(c) != it->neg) return 1;
            break;
        default:
            if (rx_is_space(c) != it->neg) return 1;
            break;
        }
    }
    return 0;
}

static int rx_class_slow(const RxClass *cl, uint32_t c, int ic) {
    int found = rx_class_one(cl, c);
    if (!found && ic) {
        uint32_t u = rx_upper(c);
        found = rx_class_one(cl, rx_fold(c)) || (u != c && rx_class_one(cl, u));
    }
    return found != cl->negated;
}

static int rx_class_holds(const RxClass *cl, uint32_t c, int ic) {
    if (c < 128) {
        const uint64_t *bits = ic ? cl->ascii_ic : cl->ascii;
        return (bits[c >> 6] >> (c & 63)) & 1;
    }
    return rx_class_slow(cl, c, ic);
}

static RxClass *rx_class_new(Rx *re, RxItem *items, size_t n, int negated) {
    RxClass *cl = (RxClass *)rx_alloc(re, sizeof(RxClass));
    uint32_t c;
    cl->items = (RxItem *)rx_alloc(re, sizeof(RxItem) * (n ? n : 1));
    if (n) memcpy(cl->items, items, sizeof(RxItem) * n);
    cl->n = n;
    cl->negated = negated;
    for (c = 0; c < 128; c++) {
        if (rx_class_slow(cl, c, 0)) cl->ascii[c >> 6] |= 1ULL << (c & 63);
        if (rx_class_slow(cl, c, 1)) cl->ascii_ic[c >> 6] |= 1ULL << (c & 63);
    }
    return cl;
}

/* ---- the text of a pattern, as Rust's `{:?}` writes it, for its errors */

static void rx_debug_quote(SB *b, const AStr *s) {
    size_t k = 0;
    char esc[24];
    sb_putc(b, '"');
    while (k < s->len) {
        int cl;
        uint32_t c = utf8_decode(s->data + k, &cl);
        switch (c) {
        case '"': sb_puts(b, "\\\""); break;
        case '\\': sb_puts(b, "\\\\"); break;
        case '\n': sb_puts(b, "\\n"); break;
        case '\r': sb_puts(b, "\\r"); break;
        case '\t': sb_puts(b, "\\t"); break;
        case 0: sb_puts(b, "\\0"); break;
        default:
            if (c < 0x20 || (c >= 0x7f && c < 0xA0) ||
                (c >= 0xA0 && ahs_in_ranges(ahs_escaped_tab, ahs_escaped_tab_n, c))) {
                snprintf(esc, sizeof esc, "\\u{%x}", (unsigned)c);
                sb_puts(b, esc);
            } else {
                sb_put(b, s->data + k, (size_t)cl);
            }
        }
        k += (size_t)(cl > 0 ? cl : 1);
    }
    sb_putc(b, '"');
}

/* ---- parsing */

typedef struct {
    uint32_t *cp;
    size_t n, at, groups;
    int64_t flags;
    Rx *re;
    const AStr *source;
} RxParser;

static AHS_NORETURN void rx_fail(RxParser *p, const char *what) {
    SB b = {NULL, 0, 0};
    char small[1024];
    sb_puts(&b, "re.error: ");
    sb_puts(&b, what);
    {
        char at[48];
        snprintf(at, sizeof at, " at position %zu in the pattern ", p->at);
        sb_puts(&b, at);
    }
    rx_debug_quote(&b, p->source);
    free(p->cp);
    rx_free(p->re);
    if (b.len < sizeof small) {
        memcpy(small, b.p, b.len);
        small[b.len] = '\0';
        free(b.p);
        ahs_fail("%s", small);
    }
    ahs_fail("%s", b.p); /* rare: a very long pattern; the text is left to the process */
}

static int rx_peek(RxParser *p, uint32_t *c) {
    if (p->at >= p->n) return 0;
    *c = p->cp[p->at];
    return 1;
}

static int rx_eat(RxParser *p, uint32_t c) {
    if (p->at < p->n && p->cp[p->at] == c) {
        p->at++;
        return 1;
    }
    return 0;
}

static RxNode *rx_node(RxParser *p, int kind) {
    RxNode *n = (RxNode *)rx_alloc(p->re, sizeof(RxNode));
    n->kind = kind;
    n->which = -1;
    n->max = -1;
    return n;
}

static RxNode *rx_wrap(RxParser *p, int kind, RxNode *inner) {
    RxNode *n = rx_node(p, kind);
    n->kids = (RxNode **)rx_alloc(p->re, sizeof(RxNode *));
    n->kids[0] = inner;
    n->nkids = 1;
    return n;
}

static RxNode *rx_list_node(RxParser *p, int kind, RxNode **items, size_t count) {
    RxNode *n = rx_node(p, kind);
    n->kids = (RxNode **)rx_alloc(p->re, sizeof(RxNode *) * (count ? count : 1));
    if (count) memcpy(n->kids, items, sizeof(RxNode *) * count);
    n->nkids = count;
    return n;
}

static void rx_skip_verbose(RxParser *p) {
    uint32_t c;
    if (!(p->flags & RX_VERBOSE)) return;
    while (rx_peek(p, &c)) {
        if (rx_is_space(c)) {
            p->at++;
        } else if (c == '#') {
            while (rx_peek(p, &c)) {
                p->at++;
                if (c == '\n') break;
            }
        } else {
            break;
        }
    }
}

static RxNode *rx_alternation(RxParser *p);

static int rx_number(RxParser *p, uint32_t *out) {
    size_t start = p->at;
    uint64_t v = 0;
    while (p->at < p->n && p->cp[p->at] >= '0' && p->cp[p->at] <= '9') {
        if (v <= 0xFFFFFFFFULL) v = v * 10 + (p->cp[p->at] - '0');
        p->at++;
    }
    if (p->at == start || v > 0xFFFFFFFFULL) return 0; /* Rust's parse::<u32> fails too */
    *out = (uint32_t)v;
    return 1;
}

/* The character an escape stands for: 1 with it in `*out`, 0 when it stands for none. */
static int rx_plain_escape(RxParser *p, uint32_t c, uint32_t *out) {
    switch (c) {
    case 'n': *out = '\n'; return 1;
    case 't': *out = '\t'; return 1;
    case 'r': *out = '\r'; return 1;
    case 'f': *out = 0x0c; return 1;
    case 'v': *out = 0x0b; return 1;
    case 'a': *out = 0x07; return 1;
    case '0': *out = 0; return 1;
    case 'x':
    case 'u':
    case 'U': {
        /* As the interpreter reads it: up to `len` characters, which must make `len` bytes,
           then a number of base 16 (a `+` may lead) that is a character. */
        size_t len = c == 'x' ? 2 : c == 'u' ? 4 : 8, k, taken = 0, bytes = 0, from;
        uint64_t v = 0;
        int ok = 1;
        char what[32];
        while (taken < len && p->at + taken < p->n) {
            uint32_t d = p->cp[p->at + taken];
            bytes += d < 0x80 ? 1 : d < 0x800 ? 2 : d < 0x10000 ? 3 : 4;
            taken++;
        }
        if (bytes != len) {
            snprintf(what, sizeof what, "incomplete escape \\%c", (char)c);
            rx_fail(p, what);
        }
        from = taken > 1 && p->cp[p->at] == '+' ? 1 : 0;
        if (taken == from) ok = 0;
        for (k = from; k < taken && ok; k++) {
            uint32_t d = p->cp[p->at + k];
            int h = d < 128 ? ahs_hex_digit((char)d) : -1;
            if (h < 0)
                ok = 0;
            else
                v = v * 16 + (uint64_t)h;
        }
        p->at += len;
        if (!ok || v > 0x10FFFF || (v >= 0xD800 && v <= 0xDFFF)) rx_fail(p, "bad escape");
        *out = v;
        return 1;
    }
    default:
        if (c < 128 && ((c >= '0' && c <= '9') || (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z')))
            return 0;
        *out = c;
        return 1;
    }
}

static void rx_bad_escape(RxParser *p, uint32_t c) {
    SB b = {NULL, 0, 0};
    char small[64];
    sb_puts(&b, "bad escape \\");
    sb_put_cp(&b, c);
    memcpy(small, b.p, b.len < sizeof small - 1 ? b.len : sizeof small - 1);
    small[b.len < sizeof small - 1 ? b.len : sizeof small - 1] = '\0';
    free(b.p);
    rx_fail(p, small);
}

static RxNode *rx_class_node(RxParser *p, int kind, int negated) {
    RxItem it;
    RxNode *n = rx_node(p, RN_CLASS);
    memset(&it, 0, sizeof it);
    it.kind = (uint8_t)kind;
    n->cls = rx_class_new(p->re, &it, 1, negated);
    return n;
}

static RxNode *rx_escape(RxParser *p) {
    uint32_t c, plain;
    RxNode *n;
    if (!rx_peek(p, &c)) rx_fail(p, "bad escape (end of pattern)");
    p->at++;
    switch (c) {
    case 'd': case 'D': return rx_class_node(p, RXI_DIGIT, c == 'D');
    case 'w': case 'W': return rx_class_node(p, RXI_WORD, c == 'W');
    case 's': case 'S': return rx_class_node(p, RXI_SPACE, c == 'S');
    case 'b': n = rx_node(p, RN_ASSERT); n->which = RXA_BOUNDARY; return n;
    case 'B': n = rx_node(p, RN_ASSERT); n->which = RXA_NOT_BOUNDARY; return n;
    case 'A': n = rx_node(p, RN_ASSERT); n->which = RXA_TEXT_START; return n;
    case 'Z': n = rx_node(p, RN_ASSERT); n->which = RXA_TEXT_END; return n;
    default: break;
    }
    if (c >= '1' && c <= '9') {
        size_t g = c - '0';
        uint32_t d;
        if (rx_peek(p, &d) && d >= '0' && d <= '9' && g * 10 + (d - '0') <= p->groups) {
            g = g * 10 + (d - '0');
            p->at++;
        }
        if (g > p->groups) {
            char what[64];
            snprintf(what, sizeof what, "invalid group reference %zu", g);
            rx_fail(p, what);
        }
        n = rx_node(p, RN_BACKREF);
        n->which = (int)g;
        return n;
    }
    if (!rx_plain_escape(p, c, &plain)) rx_bad_escape(p, c);
    n = rx_node(p, RN_CHAR);
    n->ch = plain;
    return n;
}

static RxClass *rx_class(RxParser *p) {
    int negated = rx_eat(p, '^'), first = 1;
    RxItem *items = NULL;
    size_t n = 0, cap = 0;
    RxClass *out;
    for (;;) {
        uint32_t c, low, high, e;
        RxItem it;
        if (!rx_peek(p, &c)) {
            rx_fail(p, "unterminated character set");
        }
        p->at++;
        if (c == ']' && !first) break;
        first = 0;
        memset(&it, 0, sizeof it);
        if (c == '\\') {
            if (!rx_peek(p, &e)) {
                rx_fail(p, "bad escape (end of pattern)");
            }
            p->at++;
            if (e == 'd' || e == 'D' || e == 'w' || e == 'W' || e == 's' || e == 'S') {
                it.kind = e == 'd' || e == 'D' ? RXI_DIGIT : e == 'w' || e == 'W' ? RXI_WORD : RXI_SPACE;
                it.neg = e == 'D' || e == 'W' || e == 'S';
                goto push;
            }
            if (e == 'b') {
                low = 0x08;
            } else if (!rx_plain_escape(p, e, &low)) {
                rx_bad_escape(p, e);
            }
        } else {
            low = c;
        }
        if (p->at < p->n && p->cp[p->at] == '-' && p->at + 1 < p->n && p->cp[p->at + 1] != ']') {
            p->at++;
            high = p->cp[p->at];
            p->at++;
            if (high == '\\') {
                uint32_t h = p->at < p->n ? p->cp[p->at] : '\\';
                p->at++;
                if (!rx_plain_escape(p, h, &high)) {
                    rx_fail(p, "bad character range");
                }
            }
            if (high < low) {
                SB b = {NULL, 0, 0};
                char small[64];
                size_t k;
                sb_puts(&b, "bad character range ");
                sb_put_cp(&b, low);
                sb_putc(&b, '-');
                sb_put_cp(&b, high);
                k = b.len < sizeof small - 1 ? b.len : sizeof small - 1;
                memcpy(small, b.p, k);
                small[k] = '\0';
                free(b.p);
                rx_fail(p, small);
            }
            it.kind = RXI_RANGE;
            it.lo = low;
            it.hi = high;
        } else {
            it.kind = RXI_RANGE;
            it.lo = it.hi = low;
        }
    push:
        if (n == cap) {
            /* kept by the pattern, so an error frees it with the rest */
            RxItem *more;
            cap = cap ? cap * 2 : 8;
            more = (RxItem *)rx_alloc(p->re, sizeof(RxItem) * cap);
            if (n) memcpy(more, items, sizeof(RxItem) * n);
            items = more;
        }
        items[n++] = it;
    }
    out = rx_class_new(p->re, items, n, negated);
    return out;
}

static void rx_close(RxParser *p) {
    if (!rx_eat(p, ')')) rx_fail(p, "missing ), unterminated subpattern");
}

/* A group name up to `end`, as UTF-8 kept by the pattern. */
static char *rx_name(RxParser *p, uint32_t end, size_t *len) {
    SB b = {NULL, 0, 0};
    uint32_t c;
    while (rx_peek(p, &c)) {
        p->at++;
        if (c == end) {
            char *kept;
            if (!b.len) {
                free(b.p);
                rx_fail(p, "missing group name");
            }
            kept = (char *)rx_alloc(p->re, b.len + 1);
            memcpy(kept, b.p, b.len);
            *len = b.len;
            free(b.p);
            return kept;
        }
        sb_put_cp(&b, c);
    }
    free(b.p);
    rx_fail(p, "missing group name end");
}

static RxNode *rx_group(RxParser *p) {
    uint32_t c;
    RxNode *inner, *n;
    if (rx_eat(p, '?')) {
        if (!rx_peek(p, &c)) rx_fail(p, "unknown extension");
        if (c == ':') {
            p->at++;
            inner = rx_alternation(p);
            rx_close(p);
            return rx_wrap(p, RN_GROUP, inner);
        }
        if (c == '=' || c == '!') {
            p->at++;
            inner = rx_alternation(p);
            rx_close(p);
            n = rx_wrap(p, RN_LOOK, inner);
            n->ahead = 1;
            n->negated = c == '!';
            return n;
        }
        if (c == '<' && p->at + 1 < p->n && (p->cp[p->at + 1] == '=' || p->cp[p->at + 1] == '!')) {
            int negated = p->cp[p->at + 1] == '!';
            p->at += 2;
            inner = rx_alternation(p);
            rx_close(p);
            n = rx_wrap(p, RN_LOOK, inner);
            n->ahead = 0;
            n->negated = negated;
            return n;
        }
        if (c == 'P') {
            p->at++;
            if (rx_eat(p, '<')) {
                size_t len, index;
                char *name = rx_name(p, '>', &len);
                Rx *re = p->re;
                p->groups++;
                index = p->groups;
                if (re->nnames % 8 == 0) {
                    RxName *more = (RxName *)rx_alloc(re, sizeof(RxName) * (re->nnames + 8));
                    if (re->nnames) memcpy(more, re->names, sizeof(RxName) * re->nnames);
                    re->names = more;
                }
                re->names[re->nnames].name = name;
                re->names[re->nnames].len = len;
                re->names[re->nnames].index = index;
                re->nnames++;
                inner = rx_alternation(p);
                rx_close(p);
                n = rx_wrap(p, RN_GROUP, inner);
                n->which = (int)index;
                return n;
            }
            if (rx_eat(p, '=')) {
                size_t len, k;
                char *name = rx_name(p, ')', &len);
                for (k = 0; k < p->re->nnames; k++) {
                    if (p->re->names[k].len == len && memcmp(p->re->names[k].name, name, len) == 0) {
                        n = rx_node(p, RN_BACKREF);
                        n->which = (int)p->re->names[k].index;
                        return n;
                    }
                }
                {
                    char what[300];
                    snprintf(what, sizeof what, "unknown group name '%.*s'", (int)(len < 256 ? len : 256), name);
                    rx_fail(p, what);
                }
            }
            rx_fail(p, "unknown extension ?P");
        }
        if (c == '#') {
            while (rx_peek(p, &c)) {
                p->at++;
                if (c == ')') return rx_list_node(p, RN_CONCAT, NULL, 0);
            }
            rx_fail(p, "missing ), unterminated comment");
        }
        if (c < 128 && strchr("aiLmsux", (int)c) && c) {
            while (rx_peek(p, &c)) {
                p->at++;
                switch (c) {
                case 'i': p->flags |= RX_IGNORECASE; break;
                case 'm': p->flags |= RX_MULTILINE; break;
                case 's': p->flags |= RX_DOTALL; break;
                case 'x': p->flags |= RX_VERBOSE; break;
                case 'a': case 'L': case 'u': break;
                case ')': return rx_list_node(p, RN_CONCAT, NULL, 0);
                case ':':
                    inner = rx_alternation(p);
                    rx_close(p);
                    return rx_wrap(p, RN_GROUP, inner);
                default: rx_fail(p, "unknown flag");
                }
            }
            rx_fail(p, "missing ), unterminated subpattern");
        }
        rx_fail(p, "unknown extension");
    }
    p->groups++;
    {
        size_t index = p->groups;
        inner = rx_alternation(p);
        rx_close(p);
        n = rx_wrap(p, RN_GROUP, inner);
        n->which = (int)index;
        return n;
    }
}

static RxNode *rx_atom(RxParser *p) {
    uint32_t c;
    RxNode *n;
    if (!rx_peek(p, &c)) rx_fail(p, "unexpected end of pattern");
    p->at++;
    switch (c) {
    case '.': return rx_node(p, RN_ANY);
    case '^': n = rx_node(p, RN_ASSERT); n->which = RXA_LINE_START; return n;
    case '$': n = rx_node(p, RN_ASSERT); n->which = RXA_LINE_END; return n;
    case '[': n = rx_node(p, RN_CLASS); n->cls = rx_class(p); return n;
    case '(': return rx_group(p);
    case '\\': return rx_escape(p);
    case '*': case '+': case '?': rx_fail(p, "nothing to repeat");
    default: n = rx_node(p, RN_CHAR); n->ch = c; return n;
    }
}

static RxNode *rx_quantified(RxParser *p, RxNode *node) {
    for (;;) {
        uint32_t c, min, max_v;
        long max;
        RxNode *r;
        if (!rx_peek(p, &c)) return node;
        if (c == '*') {
            p->at++;
            min = 0;
            max = -1;
        } else if (c == '+') {
            p->at++;
            min = 1;
            max = -1;
        } else if (c == '?') {
            p->at++;
            min = 0;
            max = 1;
        } else if (c == '{') {
            size_t back = p->at;
            uint32_t low;
            int has_low;
            p->at++;
            has_low = rx_number(p, &low);
            if (rx_eat(p, ',')) {
                min = has_low ? low : 0;
                max = rx_number(p, &max_v) ? (long)max_v : -1;
            } else if (has_low) {
                min = low;
                max = (long)low;
            } else {
                p->at = back;
                return node;
            }
            if (!rx_eat(p, '}')) {
                p->at = back;
                return node;
            }
            if (max >= 0 && (uint32_t)max < min) rx_fail(p, "min repeat greater than max repeat");
        } else {
            return node;
        }
        if (node->kind == RN_ASSERT || node->kind == RN_REPEAT) {
            if (node->kind == RN_REPEAT) rx_fail(p, "multiple repeat");
            rx_fail(p, "nothing to repeat");
        }
        r = rx_wrap(p, RN_REPEAT, node);
        r->min = min;
        r->max = max;
        r->greedy = !rx_eat(p, '?');
        node = r;
        if (rx_peek(p, &c) && (c == '*' || c == '+' || c == '?')) rx_fail(p, "multiple repeat");
    }
}

static RxNode *rx_sequence(RxParser *p) {
    RxNode **items = NULL, *out;
    size_t n = 0, cap = 0;
    for (;;) {
        uint32_t c;
        RxNode *atom;
        rx_skip_verbose(p);
        if (!rx_peek(p, &c) || c == '|' || c == ')') break;
        atom = rx_atom(p);
        rx_skip_verbose(p);
        atom = rx_quantified(p, atom);
        if (n == cap) {
            /* kept by the pattern: an error frees it with the rest */
            RxNode **more;
            cap = cap ? cap * 2 : 8;
            more = (RxNode **)rx_alloc(p->re, sizeof(RxNode *) * cap);
            if (n) memcpy(more, items, sizeof(RxNode *) * n);
            items = more;
        }
        items[n++] = atom;
    }
    if (n == 1) return items[0];
    out = rx_node(p, RN_CONCAT);
    out->kids = items;
    out->nkids = n;
    return out;
}

static RxNode *rx_alternation(RxParser *p) {
    RxNode **opts, *first = rx_sequence(p), *out;
    size_t n = 1, cap = 4;
    if (!(p->at < p->n && p->cp[p->at] == '|')) return first;
    opts = (RxNode **)rx_alloc(p->re, sizeof(RxNode *) * cap);
    opts[0] = first;
    while (rx_eat(p, '|')) {
        if (n == cap) {
            RxNode **more = (RxNode **)rx_alloc(p->re, sizeof(RxNode *) * cap * 2);
            memcpy(more, opts, sizeof(RxNode *) * n);
            opts = more;
            cap *= 2;
        }
        opts[n++] = rx_sequence(p);
    }
    out = rx_node(p, RN_ALT);
    out->kids = opts;
    out->nkids = n;
    return out;
}

/* ---- compiling */

static int rx_can_be_empty(const RxNode *n) {
    size_t k;
    switch (n->kind) {
    case RN_CHAR: case RN_ANY: case RN_CLASS: return 0;
    case RN_ASSERT: case RN_LOOK: case RN_BACKREF: return 1;
    case RN_GROUP: return rx_can_be_empty(n->kids[0]);
    case RN_CONCAT:
        for (k = 0; k < n->nkids; k++)
            if (!rx_can_be_empty(n->kids[k])) return 0;
        return 1;
    case RN_ALT:
        for (k = 0; k < n->nkids; k++)
            if (rx_can_be_empty(n->kids[k])) return 1;
        return 0;
    default: return n->min == 0 || rx_can_be_empty(n->kids[0]);
    }
}

typedef struct {
    Rx *re;
    RxParser *p; /* for freeing the pattern's characters on an error */
} RxCompiler;

static size_t rx_emit(RxCompiler *c, size_t prog, RxInst inst) {
    RxProg *pr = &c->re->progs[prog];
    if (pr->len >= RX_SIZE_LIMIT) {
        free(c->p->cp);
        rx_free(c->re);
        ahs_fail("re.error: the pattern is too large");
    }
    if (pr->len == pr->cap) {
        pr->cap = pr->cap ? pr->cap * 2 : 16;
        pr->code = (RxInst *)realloc(pr->code, sizeof(RxInst) * pr->cap);
        if (!pr->code) ahs_fatal("out of memory");
    }
    pr->code[pr->len] = inst;
    return pr->len++;
}

static RxInst rx_inst(int op) {
    RxInst i;
    memset(&i, 0, sizeof i);
    i.op = (uint8_t)op;
    return i;
}

static size_t rx_new_prog(Rx *re) {
    if (re->nprogs == re->cap_progs) {
        re->cap_progs = re->cap_progs ? re->cap_progs * 2 : 4;
        re->progs = (RxProg *)realloc(re->progs, sizeof(RxProg) * re->cap_progs);
        if (!re->progs) ahs_fatal("out of memory");
    }
    memset(&re->progs[re->nprogs], 0, sizeof(RxProg));
    return re->nprogs++;
}

static void rx_compile_node(RxCompiler *c, size_t prog, const RxNode *n) {
    RxInst i;
    size_t k;
    switch (n->kind) {
    case RN_CHAR: i = rx_inst(RI_CHAR); i.ch = n->ch; rx_emit(c, prog, i); break;
    case RN_ANY: rx_emit(c, prog, rx_inst(RI_ANY)); break;
    case RN_CLASS: i = rx_inst(RI_CLASS); i.cls = n->cls; rx_emit(c, prog, i); break;
    case RN_ASSERT: i = rx_inst(RI_ASSERT); i.a = (size_t)n->which; rx_emit(c, prog, i); break;
    case RN_BACKREF: i = rx_inst(RI_BACKREF); i.a = (size_t)n->which; rx_emit(c, prog, i); break;
    case RN_GROUP:
        if (n->which >= 0) {
            i = rx_inst(RI_SAVE);
            i.a = 2 * (size_t)n->which;
            rx_emit(c, prog, i);
        }
        rx_compile_node(c, prog, n->kids[0]);
        if (n->which >= 0) {
            i = rx_inst(RI_SAVE);
            i.a = 2 * (size_t)n->which + 1;
            rx_emit(c, prog, i);
        }
        break;
    case RN_CONCAT:
        for (k = 0; k < n->nkids; k++) rx_compile_node(c, prog, n->kids[k]);
        break;
    case RN_ALT: {
        size_t *ends = (size_t *)rx_alloc(c->re, sizeof(size_t) * n->nkids), nends = 0, end;
        for (k = 0; k < n->nkids; k++) {
            if (k + 1 < n->nkids) {
                size_t split = rx_emit(c, prog, rx_inst(RI_SPLIT)), next;
                rx_compile_node(c, prog, n->kids[k]);
                ends[nends++] = rx_emit(c, prog, rx_inst(RI_JMP));
                next = c->re->progs[prog].len;
                c->re->progs[prog].code[split].a = split + 1;
                c->re->progs[prog].code[split].b = next;
            } else {
                rx_compile_node(c, prog, n->kids[k]);
            }
        }
        end = c->re->progs[prog].len;
        for (k = 0; k < nends; k++) c->re->progs[prog].code[ends[k]].a = end;
        break;
    }
    case RN_REPEAT: {
        const RxNode *body = n->kids[0];
        int empty = rx_can_be_empty(body);
        uint32_t m;
        for (m = 0; m < n->min; m++) rx_compile_node(c, prog, body);
        if (n->max < 0) {
            size_t top = rx_emit(c, prog, rx_inst(RI_SPLIT)), reg = c->re->registers, check = 0, out;
            if (empty) {
                c->re->registers++;
                i = rx_inst(RI_MARK);
                i.a = reg;
                rx_emit(c, prog, i);
            }
            rx_compile_node(c, prog, body);
            if (empty) {
                i = rx_inst(RI_CHECK);
                i.a = reg;
                check = rx_emit(c, prog, i);
            }
            i = rx_inst(RI_JMP);
            i.a = top;
            rx_emit(c, prog, i);
            out = c->re->progs[prog].len;
            if (empty) c->re->progs[prog].code[check].b = out;
            c->re->progs[prog].code[top].a = n->greedy ? top + 1 : out;
            c->re->progs[prog].code[top].b = n->greedy ? out : top + 1;
        } else {
            size_t count = (size_t)n->max - n->min, *skips, out;
            /* more than the size limit fails at the limit, as the interpreter does */
            skips = (size_t *)rx_alloc(c->re, sizeof(size_t) * (count < RX_SIZE_LIMIT + 1 ? (count ? count : 1) : RX_SIZE_LIMIT + 1));
            for (k = 0; k < count; k++) {
                skips[k] = rx_emit(c, prog, rx_inst(RI_SPLIT));
                rx_compile_node(c, prog, body);
            }
            out = c->re->progs[prog].len;
            for (k = 0; k < count; k++) {
                c->re->progs[prog].code[skips[k]].a = n->greedy ? skips[k] + 1 : out;
                c->re->progs[prog].code[skips[k]].b = n->greedy ? out : skips[k] + 1;
            }
        }
        break;
    }
    default: { /* RN_LOOK */
        size_t sub = rx_new_prog(c->re);
        rx_compile_node(c, sub, n->kids[0]);
        rx_emit(c, sub, rx_inst(RI_MATCH));
        i = rx_inst(RI_LOOK);
        i.ahead = (uint8_t)n->ahead;
        i.negated = (uint8_t)n->negated;
        i.a = sub;
        rx_emit(c, prog, i);
        break;
    }
    }
}

/* What every match's first character must fit, or none when a match can start without
   taking one. */
static void rx_first_steps(Rx *re) {
    RxProg *pr = &re->progs[0];
    char *seen = (char *)calloc(pr->len ? pr->len : 1, 1);
    size_t *todo = (size_t *)malloc(sizeof(size_t) * (2 * pr->len + 2)), ntodo = 0;
    if (!seen || !todo) ahs_fatal("out of memory");
    re->first = (RxInst *)malloc(sizeof(RxInst) * (pr->len ? pr->len : 1));
    re->nfirst = 0;
    re->has_first = 1;
    todo[ntodo++] = 0;
    while (ntodo) {
        size_t pc = todo[--ntodo];
        RxInst *in;
        if (pc >= pr->len || seen[pc]) continue;
        seen[pc] = 1;
        in = &pr->code[pc];
        switch (in->op) {
        case RI_CHAR: case RI_ANY: case RI_CLASS: re->first[re->nfirst++] = *in; break;
        case RI_SPLIT: todo[ntodo++] = in->a; todo[ntodo++] = in->b; break;
        case RI_JMP: todo[ntodo++] = in->a; break;
        case RI_SAVE: case RI_MARK: todo[ntodo++] = pc + 1; break;
        default: re->has_first = 0; ntodo = 0; break;
        }
    }
    free(seen);
    free(todo);
}

static Rx *rx_compile(const AStr *source, int64_t flags) {
    RxParser p;
    RxCompiler c;
    RxNode *node;
    Rx *re = (Rx *)calloc(1, sizeof(Rx));
    size_t k = 0, n = 0;
    if (!re) ahs_fatal("out of memory");
    memset(&p, 0, sizeof p);
    p.cp = (uint32_t *)malloc(sizeof(uint32_t) * (source->len + 1));
    if (!p.cp) ahs_fatal("out of memory");
    while (k < source->len) {
        int cl;
        p.cp[n++] = utf8_decode(source->data + k, &cl);
        k += (size_t)(cl > 0 ? cl : 1);
    }
    p.n = n;
    p.flags = flags;
    p.re = re;
    p.source = source;
    node = rx_alternation(&p);
    if (p.at < p.n) rx_fail(&p, "unbalanced parenthesis");
    c.re = re;
    c.p = &p;
    rx_new_prog(re);
    rx_compile_node(&c, 0, node);
    rx_emit(&c, 0, rx_inst(RI_MATCH));
    free(p.cp);
    re->groups = p.groups + 1;
    re->flags = p.flags;
    rx_first_steps(re);
    re->names_value = ahs_map_new();
    for (k = 0; k < re->nnames; k++) {
        AV key = ahs_str_new(re->names[k].name, re->names[k].len), val = ahs_int((int64_t)re->names[k].index);
        ahs_map_set(re->names_value, key, val);
        ahs_release(key);
    }
    return re;
}

/* ---- matching */

enum { RF_BRANCH, RF_SAVE, RF_REGISTER };
typedef struct {
    uint8_t kind;
    size_t a;
    long b;
} RxFrame;
typedef struct {
    RxFrame *f;
    size_t len, cap;
    int heap; /* `f` was allocated (else it is the run's own first buffer) */
} RxStack;

/* One search's state. Short patterns keep their groups, registers and first backtracking
   stack inside the run itself, so a search allocates nothing. */
typedef struct {
    const Rx *re;
    const uint32_t *text;
    size_t len;
    long *caps;
    size_t *registers;
    uint64_t steps;
    RxStack *stacks; /* one for each depth of look-arounds */
    size_t nstacks;
    RxStack stack0;
    long small_caps[32];
    size_t small_registers[8];
    RxFrame small_frames[64];
} RxRun;

static void rx_run_init(RxRun *r, const Rx *re, const uint32_t *text, size_t len) {
    size_t k;
    r->re = re;
    r->text = text;
    r->len = len;
    r->steps = 0;
    r->caps = 2 * re->groups <= 32 ? r->small_caps : (long *)malloc(sizeof(long) * 2 * re->groups);
    r->registers = re->registers <= 8 ? r->small_registers
                                      : (size_t *)malloc(sizeof(size_t) * re->registers);
    if (!r->caps || !r->registers) ahs_fatal("out of memory");
    for (k = 0; k < 2 * re->groups; k++) r->caps[k] = -1;
    for (k = 0; k < re->registers; k++) r->registers[k] = (size_t)-1;
    r->stack0.f = r->small_frames;
    r->stack0.len = 0;
    r->stack0.cap = 64;
    r->stack0.heap = 0;
    r->stacks = &r->stack0;
    r->nstacks = 1;
}

static void rx_run_free(RxRun *r) {
    size_t k;
    for (k = 0; k < r->nstacks; k++)
        if (r->stacks[k].heap) free(r->stacks[k].f);
    if (r->stacks != &r->stack0) free(r->stacks);
    if (r->caps != r->small_caps) free(r->caps);
    if (r->registers != r->small_registers) free(r->registers);
    r->stacks = NULL;
    r->nstacks = 0;
    r->caps = NULL;
    r->registers = NULL;
}

static void rx_push(RxStack *s, uint8_t kind, size_t a, long b) {
    if (s->len == s->cap) {
        size_t cap = s->cap ? s->cap * 2 : 64;
        RxFrame *more;
        if (s->heap) {
            more = (RxFrame *)realloc(s->f, sizeof(RxFrame) * cap);
        } else {
            more = (RxFrame *)malloc(sizeof(RxFrame) * cap);
            if (more && s->len) memcpy(more, s->f, sizeof(RxFrame) * s->len);
        }
        if (!more) ahs_fatal("out of memory");
        s->f = more;
        s->cap = cap;
        s->heap = 1;
    }
    s->f[s->len].kind = kind;
    s->f[s->len].a = a;
    s->f[s->len].b = b;
    s->len++;
}

static int rx_assert(const RxRun *r, size_t which, size_t sp) {
    const uint32_t *t = r->text;
    size_t n = r->len;
    int multi = (r->re->flags & RX_MULTILINE) != 0;
    switch (which) {
    case RXA_LINE_START: return sp == 0 || (multi && t[sp - 1] == '\n');
    case RXA_LINE_END: return sp == n || (sp + 1 == n && t[sp] == '\n') || (multi && t[sp] == '\n');
    case RXA_TEXT_START: return sp == 0;
    case RXA_TEXT_END: return sp == n;
    default: {
        int before = sp > 0 && rx_is_word(t[sp - 1]), after = sp < n && rx_is_word(t[sp]);
        return (before != after) == (which == RXA_BOUNDARY);
    }
    }
}

/* Runs program `prog` from `start`: the end of the match, or -1. `end` (or -1) asks for a
   match that ends there; `nonempty` for one that is not empty. */
static long rx_exec(RxRun *r, size_t prog, size_t start, long end, int nonempty, size_t depth) {
    const Rx *re = r->re;
    const RxInst *code = re->progs[prog].code;
    const uint32_t *text = r->text;
    size_t len = r->len, pc = 0, sp = start;
    int ic = (re->flags & RX_IGNORECASE) != 0, dotall = (re->flags & RX_DOTALL) != 0;
    RxStack *stack;
    if (depth >= r->nstacks) {
        size_t old = r->nstacks;
        RxStack *more = (RxStack *)malloc(sizeof(RxStack) * (depth + 1));
        if (!more) ahs_fatal("out of memory");
        memcpy(more, r->stacks, sizeof(RxStack) * old);
        memset(more + old, 0, sizeof(RxStack) * (depth + 1 - old));
        if (r->stacks != &r->stack0) free(r->stacks);
        r->stacks = more;
        r->nstacks = depth + 1;
    }
    r->stacks[depth].len = 0;
    for (;;) {
        const RxInst *in;
        int ok;
        if (++r->steps > RX_STEP_LIMIT) {
            rx_run_free(r);
            ahs_fail("re: the pattern backtracks too long on this text");
        }
        in = &code[pc];
        switch (in->op) {
        case RI_CHAR:
            ok = sp < len && (text[sp] == in->ch || (ic && rx_fold(text[sp]) == rx_fold(in->ch)));
            if (ok) {
                sp++;
                pc++;
            }
            break;
        case RI_ANY:
            ok = sp < len && (dotall || text[sp] != '\n');
            if (ok) {
                sp++;
                pc++;
            }
            break;
        case RI_CLASS:
            ok = sp < len && rx_class_holds(in->cls, text[sp], ic);
            if (ok) {
                sp++;
                pc++;
            }
            break;
        case RI_ASSERT:
            ok = rx_assert(r, in->a, sp);
            pc++;
            break;
        case RI_SPLIT:
            stack = &r->stacks[depth];
            rx_push(stack, RF_BRANCH, in->b, (long)sp);
            pc = in->a;
            ok = 1;
            break;
        case RI_JMP:
            pc = in->a;
            ok = 1;
            break;
        case RI_SAVE:
            rx_push(&r->stacks[depth], RF_SAVE, in->a, r->caps[in->a]);
            r->caps[in->a] = (long)sp;
            pc++;
            ok = 1;
            break;
        case RI_MARK:
            rx_push(&r->stacks[depth], RF_REGISTER, in->a, (long)r->registers[in->a]);
            r->registers[in->a] = sp;
            pc++;
            ok = 1;
            break;
        case RI_CHECK:
            pc = r->registers[in->a] == sp ? in->b : pc + 1;
            ok = 1;
            break;
        case RI_BACKREF: {
            long a = r->caps[2 * in->a], b = r->caps[2 * in->a + 1];
            ok = 0;
            if (a >= 0 && b >= 0 && b >= a) {
                size_t n = (size_t)(b - a), k;
                ok = sp + n <= len;
                for (k = 0; ok && k < n; k++) {
                    uint32_t x = text[(size_t)a + k], y = text[sp + k];
                    ok = x == y || (ic && rx_fold(x) == rx_fold(y));
                }
                if (ok) {
                    sp += n;
                    pc++;
                }
            }
            break;
        }
        case RI_LOOK: {
            size_t ncaps = 2 * re->groups;
            long *saved = (long *)malloc(sizeof(long) * (ncaps ? ncaps : 1));
            int found = 0;
            if (!saved) ahs_fatal("out of memory");
            memcpy(saved, r->caps, sizeof(long) * ncaps);
            if (in->ahead) {
                found = rx_exec(r, in->a, sp, -1, 0, depth + 1) >= 0;
            } else {
                size_t from = sp + 1;
                while (from-- > 0) {
                    if (rx_exec(r, in->a, from, (long)sp, 0, depth + 1) >= 0) {
                        found = 1;
                        break;
                    }
                }
            }
            if (in->negated || !found) memcpy(r->caps, saved, sizeof(long) * ncaps);
            free(saved);
            pc++;
            ok = found != in->negated;
            break;
        }
        default: /* RI_MATCH */
            ok = (end < 0 || (size_t)end == sp) && !(nonempty && sp == start);
            if (ok) {
                r->stacks[depth].len = 0;
                return (long)sp;
            }
            break;
        }
        if (ok) continue;
        stack = &r->stacks[depth];
        for (;;) {
            RxFrame f;
            if (!stack->len) return -1;
            f = stack->f[--stack->len];
            if (f.kind == RF_BRANCH) {
                pc = f.a;
                sp = (size_t)f.b;
                break;
            }
            if (f.kind == RF_SAVE)
                r->caps[f.a] = f.b;
            else
                r->registers[f.a] = (size_t)f.b;
        }
    }
}

/* The first match at `from` or after (`anchored`: only at `from`). */
static int rx_find(RxRun *r, size_t from, int anchored, int whole, int nonempty) {
    const Rx *re = r->re;
    size_t last = anchored ? from : r->len, start, k;
    int ic = (re->flags & RX_IGNORECASE) != 0, dotall = (re->flags & RX_DOTALL) != 0;
    for (start = from; start <= last; start++) {
        long stop;
        if (re->has_first) {
            int fits = 0;
            if (start < r->len) {
                uint32_t c = r->text[start];
                for (k = 0; k < re->nfirst && !fits; k++) {
                    const RxInst *s = &re->first[k];
                    if (s->op == RI_CHAR)
                        fits = c == s->ch || (ic && rx_fold(c) == rx_fold(s->ch));
                    else if (s->op == RI_ANY)
                        fits = dotall || c != '\n';
                    else
                        fits = rx_class_holds(s->cls, c, ic);
                }
            }
            if (!fits) continue;
        }
        for (k = 0; k < 2 * re->groups; k++) r->caps[k] = -1;
        stop = rx_exec(r, 0, start, whole ? (long)r->len : -1, nonempty && start == from, 0);
        if (stop >= 0) {
            r->caps[0] = (long)start;
            r->caps[1] = stop;
            return 1;
        }
    }
    return 0;
}

/* ---- the patterns of a run, kept */

#define RX_CACHE 64
static Rx *rx_cache[RX_CACHE];
static size_t rx_cache_n = 0;

static Rx *rx_pattern(AV value, AV flags_v) {
    int64_t flags;
    AV source;
    size_t k;
    Rx *re;
    switch (flags_v.tag) {
    case AT_INT: flags = flags_v.u.i; break;
    case AT_UNIT: flags = 0; break;
    case AT_BOOL: flags = flags_v.u.b; break;
    default: ahs_fail("re: flags must be an Int, found %s", ahs_type_name(flags_v));
    }
    if (value.tag == AT_STR) {
        source = value;
    } else if (value.tag == AT_MAP) {
        static AV k_pattern = {0}, k_flags = {0};
        size_t pp, pf;
        if (k_pattern.tag != AT_STR) {
            k_pattern = ahs_str_new("pattern", 7);
            k_flags = ahs_str_new("flags", 5);
        }
        if (ahs_map_find(value.u.m, k_pattern.u.s, &pp) && ahs_map_find(value.u.m, k_flags.u.s, &pf) &&
            value.u.m->vals[pp].tag == AT_STR && value.u.m->vals[pf].tag == AT_INT) {
            flags |= value.u.m->vals[pf].u.i;
            source = value.u.m->vals[pp];
        } else {
            ahs_fail("re: a pattern is a text or what re.compile gives");
        }
    } else {
        ahs_fail("re: a pattern is a text, found %s", ahs_type_name(value));
    }
    for (k = 0; k < rx_cache_n; k++) {
        re = rx_cache[k];
        if (re->key_flags == flags &&
            (re->source.u.s == source.u.s || ahs_key_eq(re->source.u.s, source.u.s))) {
            if (k > 0) { /* the newest first */
                memmove(rx_cache + 1, rx_cache, sizeof(Rx *) * k);
                rx_cache[0] = re;
            }
            return re;
        }
    }
    re = rx_compile(source.u.s, flags);
    re->source = ahs_retain(source);
    re->key_flags = flags;
    if (rx_cache_n == RX_CACHE) rx_free(rx_cache[--rx_cache_n]);
    memmove(rx_cache + 1, rx_cache, sizeof(Rx *) * rx_cache_n);
    rx_cache[0] = re;
    rx_cache_n++;
    return re;
}

/* The characters of a text, and where each starts in its bytes (with one more for the end). */
typedef struct {
    uint32_t *cp;
    size_t *at;
    size_t n;
    uint32_t small_cp[256];
    size_t small_at[257];
} RxText;

/* Fills `t` in place (it points into itself while the text is short). */
static void rx_text_init(RxText *t, AV s, const char *what) {
    size_t k = 0, len;
    if (s.tag != AT_STR) ahs_fail("re: %s must be a text, found %s", what, ahs_type_name(s));
    len = s.u.s->len;
    if (len <= 256) {
        t->cp = t->small_cp;
        t->at = t->small_at;
    } else {
        t->cp = (uint32_t *)malloc(sizeof(uint32_t) * (len + 1));
        t->at = (size_t *)malloc(sizeof(size_t) * (len + 2));
        if (!t->cp || !t->at) ahs_fatal("out of memory");
    }
    t->n = 0;
    while (k < len) {
        unsigned char b = (unsigned char)s.u.s->data[k];
        t->at[t->n] = k;
        if (b < 0x80) {
            t->cp[t->n++] = b;
            k++;
        } else {
            int cl;
            t->cp[t->n++] = utf8_decode(s.u.s->data + k, &cl);
            k += (size_t)(cl > 0 ? cl : 1);
        }
    }
    t->at[t->n] = len;
}

static void rx_text_free(RxText *t) {
    if (t->cp != t->small_cp) free(t->cp);
    if (t->at != t->small_at) free(t->at);
}

static AV rx_slice(AV s, const RxText *t, size_t a, size_t b) {
    return ahs_str_new(s.u.s->data + t->at[a], t->at[b] - t->at[a]);
}

static AV rx_group_text(AV s, const RxText *t, const long *caps, size_t g) {
    if (caps[2 * g] < 0 || caps[2 * g + 1] < 0) return ahs_unit();
    return rx_slice(s, t, (size_t)caps[2 * g], (size_t)caps[2 * g + 1]);
}

static AV rx_tuple(AV list) {
    list.u.l->tuple = ahs_py_order;
    return list;
}

static AV rx_k_mark = {0}, rx_k_string = {0}, rx_k_spans = {0}, rx_k_names = {0};

static AV rx_match_value(const Rx *re, AV s, const long *caps) {
#define k_mark rx_k_mark
#define k_string rx_k_string
#define k_spans rx_k_spans
#define k_names rx_k_names
    AV d = ahs_map_new(), spans = ahs_list_new(2 * re->groups), t = ahs_bool(1);
    size_t g;
    if (k_mark.tag != AT_STR) {
        k_mark = ahs_str_new("__re_match__", 12);
        k_string = ahs_str_new("string", 6);
        k_spans = ahs_str_new("spans", 5);
        k_names = ahs_str_new("names", 5);
    }
    for (g = 0; g < 2 * re->groups; g += 2) {
        int none = caps[g] < 0 || caps[g + 1] < 0;
        ahs_list_push_move(spans, ahs_int(none ? -1 : caps[g]));
        ahs_list_push_move(spans, ahs_int(none ? -1 : caps[g + 1]));
    }
    /* a fresh map: the four keys are added without a search */
    ahs_map_add_new(d.u.m, k_mark, t);
    ahs_map_add_new(d.u.m, k_string, s);
    ahs_map_add_new(d.u.m, k_spans, spans);
    ahs_map_add_new(d.u.m, k_names, re->names_value);
    ahs_release(spans);
    return d;
#undef k_mark
#undef k_string
#undef k_spans
#undef k_names
}

/* `re.search`, `re.match`, `re.fullmatch` (`mode` 0, 1, 2): the match or `None`. */
AHS_FN AV ahs_f___py_rx_find(AV p, AV s, AV flags, AV mode) {
    Rx *re = rx_pattern(p, flags);
    RxText t;
    rx_text_init(&t, s, "the text");
    RxRun r;
    int64_t m = mode.tag == AT_INT ? mode.u.i : 0;
    AV out = ahs_unit();
    rx_run_init(&r, re, t.cp, t.n);
    if (rx_find(&r, 0, m != 0, m == 2, 0)) out = rx_match_value(re, s, r.caps);
    rx_run_free(&r);
    rx_text_free(&t);
    return out;
}

/* Every match in order, as Python's `finditer` finds them: after an empty match the next
   must not be empty at the same place. `each` is called with the run's groups. */
typedef void (*RxEach)(void *ctx, const long *caps);

static void rx_each_match(const Rx *re, const RxText *t, size_t limit, RxEach each, void *ctx) {
    RxRun r;
    size_t pos = 0, count = 0;
    int nonempty = 0;
    rx_run_init(&r, re, t->cp, t->n);
    while (pos <= t->n && (limit == 0 || count < limit)) {
        long a, b;
        if (!rx_find(&r, pos, 0, 0, nonempty)) break;
        a = r.caps[0];
        b = r.caps[1];
        each(ctx, r.caps);
        count++;
        nonempty = a == b;
        pos = (size_t)b;
    }
    rx_run_free(&r);
}

typedef struct {
    const Rx *re;
    AV s, out;
    const RxText *t;
} RxAllCtx;

static void rx_findall_one(void *ctx, const long *caps) {
    RxAllCtx *c = (RxAllCtx *)ctx;
    AV v;
    if (c->re->groups == 1) {
        v = rx_group_text(c->s, c->t, caps, 0);
    } else if (c->re->groups == 2) {
        v = rx_group_text(c->s, c->t, caps, 1);
        if (v.tag == AT_UNIT) v = ahs_str_new("", 0);
    } else {
        size_t g;
        v = ahs_list_new(c->re->groups - 1);
        for (g = 1; g < c->re->groups; g++) {
            AV x = rx_group_text(c->s, c->t, caps, g);
            ahs_list_push_move(v, x.tag == AT_UNIT ? ahs_str_new("", 0) : x);
        }
        v = rx_tuple(v);
    }
    ahs_list_push_move(c->out, v);
}

/* `re.findall`: the whole matches, or the one group, or lists of the groups. */
AHS_FN AV ahs_f___py_rx_findall(AV p, AV s, AV flags) {
    Rx *re = rx_pattern(p, flags);
    RxText t;
    rx_text_init(&t, s, "the text");
    RxAllCtx c;
    c.re = re;
    c.s = s;
    c.t = &t;
    c.out = ahs_list_new(4);
    rx_each_match(re, &t, 0, rx_findall_one, &c);
    rx_text_free(&t);
    return c.out;
}

static void rx_finditer_one(void *ctx, const long *caps) {
    RxAllCtx *c = (RxAllCtx *)ctx;
    ahs_list_push_move(c->out, rx_match_value(c->re, c->s, caps));
}

/* `re.finditer`: the matches, at most `limit` (0: all). */
AHS_FN AV ahs_f___py_rx_finditer(AV p, AV s, AV flags, AV limit) {
    Rx *re = rx_pattern(p, flags);
    RxText t;
    rx_text_init(&t, s, "the text");
    RxAllCtx c;
    int64_t lim = limit.tag == AT_INT ? limit.u.i : 0;
    c.re = re;
    c.s = s;
    c.t = &t;
    c.out = ahs_list_new(4);
    rx_each_match(re, &t, lim > 0 ? (size_t)lim : 0, rx_finditer_one, &c);
    rx_text_free(&t);
    return c.out;
}

/* Checks a replacement text before anything is built: the group references and the escapes
   it may hold. */
static void rx_check_repl(const Rx *re, const AStr *r) {
    size_t i = 0, n = r->len;
    const char *s = r->data;
    while (i < n) {
        char e;
        if (s[i] != '\\' || i + 1 == n) {
            i++;
            continue;
        }
        e = s[i + 1];
        i += 2;
        if (e >= '0' && e <= '9') {
            size_t g = (size_t)(e - '0');
            if (i < n && s[i] >= '0' && s[i] <= '9') g = g * 10 + (size_t)(s[i++] - '0');
            if (g >= re->groups) ahs_fail("re.error: invalid group reference %zu", g);
        } else if (e == 'g' && i < n && s[i] == '<') {
            const char *close = (const char *)memchr(s + i, '>', n - i);
            size_t g = 0, len, k;
            int digits = 1;
            if (!close) ahs_fail("re.error: missing >, unterminated name");
            len = (size_t)(close - (s + i + 1));
            {
                /* a number as Rust reads one: a `+` may lead */
                size_t from = len > 1 && s[i + 1] == '+' ? 1 : 0;
                for (k = from; k < len; k++) {
                    char d = s[i + 1 + k];
                    if (d < '0' || d > '9') digits = 0;
                }
                if (!(digits && len > from && len - from < 19)) digits = 0;
                if (digits)
                    for (k = from; k < len; k++) g = g * 10 + (size_t)(s[i + 1 + k] - '0');
            }
            if (!digits) {
                int found = 0;
                for (k = 0; k < re->nnames; k++) {
                    if (re->names[k].len == len && memcmp(re->names[k].name, s + i + 1, len) == 0) {
                        g = re->names[k].index;
                        found = 1;
                        break;
                    }
                }
                if (!found) ahs_fail("re: unknown group name '%.*s'", (int)len, s + i + 1);
            }
            if (g >= re->groups) ahs_fail("re.error: invalid group reference %zu", g);
            i = (size_t)(close - s) + 1;
        } else if ((e >= 'a' && e <= 'z') || (e >= 'A' && e <= 'Z')) {
            if (e != 'n' && e != 't' && e != 'r' && e != 'g') ahs_fail("re.error: bad escape \\%c", e);
            if (e == 'g') ahs_fail("re.error: bad escape \\g");
        }
    }
}

/* What `repl` gives for one match, `rx_check_repl` having passed it. */
static void rx_expand(const Rx *re, const AStr *r, AV s, const RxText *t, const long *caps, SB *out) {
    size_t i = 0, n = r->len;
    const char *p = r->data;
    while (i < n) {
        char e;
        size_t g = 0;
        if (p[i] != '\\' || i + 1 == n) {
            sb_putc(out, p[i]);
            i++;
            continue;
        }
        e = p[i + 1];
        i += 2;
        if (e >= '0' && e <= '9') {
            g = (size_t)(e - '0');
            if (i < n && p[i] >= '0' && p[i] <= '9') g = g * 10 + (size_t)(p[i++] - '0');
        } else if (e == 'g' && i < n && p[i] == '<') {
            const char *close = (const char *)memchr(p + i, '>', n - i);
            size_t len = (size_t)(close - (p + i + 1)), k, from = len > 1 && p[i + 1] == '+' ? 1 : 0;
            int digits = len > from && len - from < 19;
            for (k = from; k < len; k++)
                if (p[i + 1 + k] < '0' || p[i + 1 + k] > '9') digits = 0;
            if (digits) {
                for (k = from; k < len; k++) g = g * 10 + (size_t)(p[i + 1 + k] - '0');
            } else {
                for (k = 0; k < re->nnames; k++)
                    if (re->names[k].len == len && memcmp(re->names[k].name, p + i + 1, len) == 0) g = re->names[k].index;
            }
            i = (size_t)(close - p) + 1;
        } else {
            switch (e) {
            case 'n': sb_putc(out, '\n'); break;
            case 't': sb_putc(out, '\t'); break;
            case 'r': sb_putc(out, '\r'); break;
            case '\\': sb_putc(out, '\\'); break;
            default:
                sb_putc(out, '\\');
                /* the whole character after the backslash */
                {
                    size_t start = i - 1, len = (size_t)utf8_len((unsigned char)p[start]);
                    if (start + len > n) len = n - start;
                    sb_put(out, p + start, len);
                    i = start + len;
                }
            }
            continue;
        }
        if (caps[2 * g] >= 0 && caps[2 * g + 1] >= 0) {
            size_t a = t->at[caps[2 * g]], b = t->at[caps[2 * g + 1]];
            sb_put(out, s.u.s->data + a, b - a);
        }
    }
}

typedef struct {
    const Rx *re;
    AV s, repl;
    const RxText *t;
    SB out;
    size_t last, n;
} RxSubCtx;

static void rx_sub_one(void *ctx, const long *caps) {
    RxSubCtx *c = (RxSubCtx *)ctx;
    size_t a = (size_t)caps[0], b = (size_t)caps[1];
    sb_put(&c->out, c->s.u.s->data + c->t->at[c->last], c->t->at[a] - c->t->at[c->last]);
    if (c->repl.tag == AT_STR) {
        rx_expand(c->re, c->repl.u.s, c->s, c->t, caps, &c->out);
    } else if (c->n < c->repl.u.l->len) {
        AV v = c->repl.u.l->items[c->n];
        if (v.tag == AT_STR) sb_put(&c->out, v.u.s->data, v.u.s->len);
    }
    c->last = b;
    c->n++;
}

/* `re.sub` with a text, or with the texts a function gave for the matches in order;
   `with_count`: `subn`. */
static AV rx_sub(AV p, AV repl, AV s, AV count, AV flags, int with_count) {
    Rx *re = rx_pattern(p, flags);
    RxText t;
    RxSubCtx c;
    int64_t lim = count.tag == AT_INT ? count.u.i : 0;
    AV text;
    if (repl.tag != AT_STR && repl.tag != AT_LIST)
        ahs_fail("re.sub: the replacement must be a text or a function, found %s", ahs_type_name(repl));
    rx_text_init(&t, s, "the text");
    if (repl.tag == AT_STR) {
        /* The interpreter reads the replacement at the first match: with none, none of its
           errors shows. */
        RxRun r;
        int any;
        rx_run_init(&r, re, t.cp, t.n);
        any = rx_find(&r, 0, 0, 0, 0);
        rx_run_free(&r);
        if (any) {
            rx_text_free(&t);
            rx_check_repl(re, repl.u.s);
            rx_text_init(&t, s, "the text");
        }
    }
    if (repl.tag == AT_LIST) {
        /* A replacement that is no text fails when its match is reached. */
        RxRun r;
        size_t pos = 0, n = 0;
        int nonempty = 0;
        rx_run_init(&r, re, t.cp, t.n);
        while (pos <= t.n && (lim <= 0 || n < (size_t)lim)) {
            long a, b;
            if (!rx_find(&r, pos, 0, 0, nonempty)) break;
            a = r.caps[0];
            b = r.caps[1];
            if (n < repl.u.l->len && repl.u.l->items[n].tag != AT_STR) {
                AV bad = repl.u.l->items[n];
                rx_run_free(&r);
                rx_text_free(&t);
                ahs_fail("re.sub: the function must give a text, gave %s", ahs_type_name(bad));
            }
            n++;
            nonempty = a == b;
            pos = (size_t)b;
        }
        rx_run_free(&r);
    }
    c.re = re;
    c.s = s;
    c.repl = repl;
    c.t = &t;
    c.out.p = NULL;
    c.out.len = c.out.cap = 0;
    c.last = 0;
    c.n = 0;
    rx_each_match(re, &t, lim > 0 ? (size_t)lim : 0, rx_sub_one, &c);
    sb_put(&c.out, s.u.s->data + t.at[c.last], t.at[t.n] - t.at[c.last]);
    rx_text_free(&t);
    if (!c.out.p) sb_puts(&c.out, "");
    text = sb_finish(&c.out);
    if (with_count) {
        AV pair = ahs_list_new(2);
        ahs_list_push_move(pair, text);
        ahs_list_push_move(pair, ahs_int((int64_t)c.n));
        return rx_tuple(pair);
    }
    return text;
}

AHS_FN AV ahs_f___py_rx_sub(AV p, AV repl, AV s, AV count, AV flags) {
    return rx_sub(p, repl, s, count, flags, 0);
}

AHS_FN AV ahs_f___py_rx_subn(AV p, AV repl, AV s, AV count, AV flags) {
    return rx_sub(p, repl, s, count, flags, 1);
}

typedef struct {
    const Rx *re;
    AV s, out;
    const RxText *t;
    size_t last;
} RxSplitCtx;

static void rx_split_one(void *ctx, const long *caps) {
    RxSplitCtx *c = (RxSplitCtx *)ctx;
    size_t g;
    ahs_list_push_move(c->out, rx_slice(c->s, c->t, c->last, (size_t)caps[0]));
    for (g = 1; g < c->re->groups; g++) ahs_list_push_move(c->out, rx_group_text(c->s, c->t, caps, g));
    c->last = (size_t)caps[1];
}

/* `re.split`: the pieces between the matches, with the groups between them. */
AHS_FN AV ahs_f___py_rx_split(AV p, AV s, AV maxsplit, AV flags) {
    Rx *re = rx_pattern(p, flags);
    RxText t;
    rx_text_init(&t, s, "the text");
    RxSplitCtx c;
    int64_t lim = maxsplit.tag == AT_INT ? maxsplit.u.i : 0;
    c.re = re;
    c.s = s;
    c.t = &t;
    c.out = ahs_list_new(4);
    c.last = 0;
    rx_each_match(re, &t, lim > 0 ? (size_t)lim : 0, rx_split_one, &c);
    ahs_list_push_move(c.out, rx_slice(s, &t, c.last, t.n));
    rx_text_free(&t);
    return c.out;
}

/* `re.compile`: the pattern and its flags, checked now. */
AHS_FN AV ahs_f___py_rx_compile(AV p, AV flags) {
    Rx *re = rx_pattern(p, flags);
    AV d = ahs_map_new(), k, v;
    AV source = p;
    if (p.tag == AT_MAP) {
        size_t pos;
        AV kp = ahs_str_new("pattern", 7);
        source = ahs_map_find(p.u.m, kp.u.s, &pos) ? p.u.m->vals[pos] : ahs_unit();
        ahs_release(kp);
    }
    k = ahs_str_new("pattern", 7);
    ahs_map_set(d, k, source);
    ahs_release(k);
    k = ahs_str_new("flags", 5);
    v = ahs_int(re->flags);
    ahs_map_set(d, k, v);
    ahs_release(k);
    k = ahs_str_new("groups", 6);
    v = ahs_int((int64_t)re->groups - 1);
    ahs_map_set(d, k, v);
    ahs_release(k);
    return d;
}

/* `re.escape`. */
AHS_FN AV ahs_f___py_rx_escape(AV s) {
    SB b = {NULL, 0, 0};
    size_t k;
    if (s.tag != AT_STR) ahs_fail("re: the text must be a text, found %s", ahs_type_name(s));
    for (k = 0; k < s.u.s->len; k++) {
        char c = s.u.s->data[k];
        if (c && strchr("()[]{}?*+-|^$\\.&~# \t\n\r\x0b\x0c", c)) sb_putc(&b, '\\');
        sb_putc(&b, c);
    }
    if (!b.p) sb_puts(&b, "");
    return sb_finish(&b);
}

/* ---- a match's methods */

typedef struct {
    AMap *d;
    AList *spans;
    AV string;
} RxMatch;

static int rx_as_match(AV m, RxMatch *out) {
    static AV k_mark = {0}, k_spans = {0}, k_string = {0};
    size_t pos;
    if (k_mark.tag != AT_STR) {
        k_mark = ahs_str_new("__re_match__", 12);
        k_spans = ahs_str_new("spans", 5);
        k_string = ahs_str_new("string", 6);
    }
    if (m.tag == AT_MAP && m.u.m->len == 4 && rx_k_mark.tag == AT_STR &&
        m.u.m->keys[0].u.s == rx_k_mark.u.s && m.u.m->keys[1].u.s == rx_k_string.u.s &&
        m.u.m->keys[2].u.s == rx_k_spans.u.s && m.u.m->keys[3].u.s == rx_k_names.u.s) {
        /* a match as `rx_match_value` made it */
        out->d = m.u.m;
        out->spans = m.u.m->vals[2].tag == AT_LIST ? m.u.m->vals[2].u.l : NULL;
        out->string = m.u.m->vals[1].tag == AT_STR ? m.u.m->vals[1] : ahs_unit();
        return 1;
    }
    if (m.tag != AT_MAP || !ahs_map_find(m.u.m, k_mark.u.s, &pos)) return 0;
    out->d = m.u.m;
    out->spans = ahs_map_find(m.u.m, k_spans.u.s, &pos) && m.u.m->vals[pos].tag == AT_LIST ? m.u.m->vals[pos].u.l : NULL;
    out->string = ahs_map_find(m.u.m, k_string.u.s, &pos) && m.u.m->vals[pos].tag == AT_STR ? m.u.m->vals[pos] : ahs_unit();
    return 1;
}

static size_t rx_spans_len(const RxMatch *m) { return m->spans ? m->spans->len / 2 : 0; }

static void rx_span(const RxMatch *m, size_t g, int64_t *a, int64_t *b) {
    *a = *b = -1;
    if (m->spans && 2 * g + 1 < m->spans->len) {
        if (m->spans->items[2 * g].tag == AT_INT) *a = m->spans->items[2 * g].u.i;
        if (m->spans->items[2 * g + 1].tag == AT_INT) *b = m->spans->items[2 * g + 1].u.i;
    }
}

static size_t rx_group_index(const RxMatch *m, AV g) {
    int64_t i;
    if (g.tag == AT_INT) {
        i = g.u.i;
    } else if (g.tag == AT_STR) {
        static AV k_names = {0};
        size_t pos, np;
        if (k_names.tag != AT_STR) k_names = ahs_str_new("names", 5);
        if (ahs_map_find(m->d, k_names.u.s, &pos) && m->d->vals[pos].tag == AT_MAP &&
            ahs_map_find(m->d->vals[pos].u.m, g.u.s, &np) && m->d->vals[pos].u.m->vals[np].tag == AT_INT) {
            i = m->d->vals[pos].u.m->vals[np].u.i;
        } else {
            ahs_fail("IndexError: no such group '%s'", g.u.s->data);
        }
    } else {
        ahs_fail("IndexError: a group is an Int or a name, found %s", ahs_type_name(g));
    }
    if (i < 0 || (size_t)i >= rx_spans_len(m)) ahs_fail("IndexError: no such group");
    return (size_t)i;
}

/* Characters `a..b` of the match's text (positions counted in characters). */
static AV rx_match_text(const RxMatch *m, size_t g) {
    int64_t a, b;
    rx_span(m, g, &a, &b);
    if (a < 0) return ahs_unit();
    if (m->string.tag != AT_STR) return ahs_str_new("", 0);
    {
        AStr *s = m->string.u.s;
        size_t from = ahs_str_offset(s, (size_t)a), to = ahs_str_offset(s, (size_t)b);
        if (to < from) to = from;
        return ahs_str_new(s->data + from, to - from);
    }
}

/* `m.group(g)` with one group (pyre.rs `match_group`). */
AHS_FN AV ahs_f___py_rx_g(AV mv, AV g) {
    RxMatch m;
    if (!rx_as_match(mv, &m)) {
        if (mv.tag == AT_MAP) ahs_fail("A match was expected, found a Map");
        ahs_fail("A match was expected, found %s (did the search find nothing?)", ahs_type_name(mv));
    }
    return rx_match_text(&m, rx_group_index(&m, g));
}

AHS_FN AV ahs_f___py_rx_m(AV mv, AV method, AV args) {
    RxMatch m;
    size_t nargs = args.tag == AT_LIST ? args.u.l->len : 0, k;
    AV *a = args.tag == AT_LIST ? args.u.l->items : NULL;
    const char *name;
    if (!rx_as_match(mv, &m)) {
        if (mv.tag == AT_MAP) ahs_fail("A match was expected, found a Map");
        ahs_fail("A match was expected, found %s (did the search find nothing?)", ahs_type_name(mv));
    }
    if (method.tag != AT_STR) ahs_fail("re: the method must be a text, found %s", ahs_type_name(method));
    name = method.u.s->data;
    if (strcmp(name, "group") == 0) {
        if (nargs <= 1) return rx_match_text(&m, nargs ? rx_group_index(&m, a[0]) : 0);
        {
            size_t *gs = (size_t *)malloc(sizeof(size_t) * nargs);
            AV all;
            if (!gs) ahs_fatal("out of memory");
            for (k = 0; k < nargs; k++) {
                /* an error here leaves `gs` to the process; it is small */
                gs[k] = rx_group_index(&m, a[k]);
            }
            all = ahs_list_new(nargs);
            for (k = 0; k < nargs; k++) ahs_list_push_move(all, rx_match_text(&m, gs[k]));
            free(gs);
            return rx_tuple(all);
        }
    }
    if (strcmp(name, "groups") == 0) {
        AV dflt = nargs ? a[0] : ahs_unit(), all = ahs_list_new(rx_spans_len(&m));
        for (k = 1; k < rx_spans_len(&m); k++) {
            AV v = rx_match_text(&m, k);
            ahs_list_push_move(all, v.tag == AT_UNIT ? ahs_retain(dflt) : v);
        }
        return rx_tuple(all);
    }
    if (strcmp(name, "groupdict") == 0) {
        static AV k_names = {0};
        size_t pos;
        AV out = ahs_map_new();
        if (k_names.tag != AT_STR) k_names = ahs_str_new("names", 5);
        if (ahs_map_find(m.d, k_names.u.s, &pos) && m.d->vals[pos].tag == AT_MAP) {
            AMap *names = m.d->vals[pos].u.m;
            size_t count = names->len, j, best;
            char *done = (char *)calloc(count ? count : 1, 1);
            if (!done) ahs_fatal("out of memory");
            /* by group number, as the interpreter sorts them */
            for (j = 0; j < count; j++) {
                int64_t low = INT64_MAX;
                best = count;
                for (k = 0; k < count; k++) {
                    if (!done[k] && names->vals[k].tag == AT_INT && names->vals[k].u.i < low) {
                        low = names->vals[k].u.i;
                        best = k;
                    }
                }
                if (best == count) break;
                done[best] = 1;
                {
                    AV v = rx_match_text(&m, (size_t)low);
                    ahs_map_set(out, names->keys[best], v);
                    ahs_release(v);
                }
            }
            free(done);
        }
        return out;
    }
    if (strcmp(name, "start") == 0 || strcmp(name, "end") == 0 || strcmp(name, "span") == 0) {
        int64_t s0, e0;
        size_t g = nargs ? rx_group_index(&m, a[0]) : 0;
        rx_span(&m, g, &s0, &e0);
        if (name[0] == 's' && name[1] == 't') return ahs_int(s0);
        if (name[0] == 'e') return ahs_int(e0);
        {
            AV pair = ahs_list_new(2);
            ahs_list_push_move(pair, ahs_int(s0));
            ahs_list_push_move(pair, ahs_int(e0));
            return rx_tuple(pair);
        }
    }
    ahs_fail("A match has no method `%s`", name);
}

/* `m[1]`, `m["name"]` of a match: its group; 0 when the map is no match. */
static int rx_group_at(AV map, AV index, AV *out) {
    RxMatch m;
    if (!rx_as_match(map, &m)) return 0;
    *out = rx_match_text(&m, rx_group_index(&m, index));
    return 1;
}

/* ---------------------------------------------------------------- methods */

AHS_FN AHS_NORETURN void ahs_no_method(AV t, const char *m) {
    /* The interpreter's words: a list, a map and a text are named bare. */
    const char *lead = (t.tag == AT_LIST || t.tag == AT_MAP || t.tag == AT_STR) ? "" : "Type ";
    ahs_fail("%s%s has no method `.%s()`", lead, ahs_type_name(t), m);
}

static AV ahs_slice_bound(AV v, size_t len, size_t dflt, size_t *out) {
    if (v.tag == AT_UNIT) {
        *out = dflt;
    } else if (v.tag == AT_INT) {
        int64_t real = v.u.i < 0 ? (int64_t)len + v.u.i : v.u.i;
        if (real < 0) real = 0;
        if (real > (int64_t)len) real = (int64_t)len;
        *out = (size_t)real;
    } else {
        ahs_fail("Slice bounds must be integers, found %s", ahs_type_name(v));
    }
    return v;
}

AHS_FN AV ahs_m_len(AV t) {
    if (t.tag == AT_LIST || t.tag == AT_STR || t.tag == AT_MAP) return ahs_f_len(t);
    ahs_no_method(t, "len");
}

AHS_FN AV ahs_m_keys(AV t) {
    if (t.tag != AT_MAP) ahs_no_method(t, "keys");
    return ahs_iter(t);
}

AHS_FN AV ahs_m_values(AV t) {
    AV out;
    size_t k;
    if (t.tag != AT_MAP) ahs_no_method(t, "values");
    ahs_map_sort(t.u.m);
    out = ahs_list_new(t.u.m->len);
    for (k = 0; k < t.u.m->len; k++) ahs_list_push_move(out, ahs_retain(t.u.m->vals[k]));
    return out;
}

AHS_FN AV ahs_m_items(AV t) {
    AV out;
    size_t k;
    if (t.tag != AT_MAP) ahs_no_method(t, "items");
    ahs_map_sort(t.u.m);
    out = ahs_list_new(t.u.m->len);
    for (k = 0; k < t.u.m->len; k++) {
        AV pair = ahs_list_new(2);
        pair.u.l->tuple = ahs_py_order;
        ahs_list_push_move(pair, ahs_key_value(t.u.m->keys[k]));
        ahs_list_push_move(pair, ahs_retain(t.u.m->vals[k]));
        ahs_list_push_move(out, pair);
    }
    return out;
}

AHS_FN AV ahs_m_get(AV t, AV key, AV dflt) {
    size_t pos;
    if (t.tag != AT_MAP) ahs_no_method(t, "get");
    {
        AKeyRoom room;
        AV k = ahs_key_borrow(key, &room);
        int found = ahs_map_find(t.u.m, k.u.s, &pos);
        ahs_release(k);
        if (found) return ahs_retain(t.u.m->vals[pos]);
    }
    return ahs_retain(dflt);
}

static const char *ahs_memmem(const char *h, size_t hn, const char *n, size_t nn) {
    size_t k;
    if (nn == 0) return h;
    if (nn > hn) return NULL;
    for (k = 0; k + nn <= hn; k++)
        if (h[k] == n[0] && !memcmp(h + k, n, nn)) return h + k;
    return NULL;
}

AHS_FN AV ahs_m_contains(AV t, AV x) {
    size_t k, pos;
    switch (t.tag) {
    case AT_LIST:
        for (k = 0; k < t.u.l->len; k++)
            if (ahs_loose_eq(t.u.l->items[k], x)) return ahs_bool(true);
        return ahs_bool(false);
    case AT_MAP: {
        AKeyRoom room;
        AV key = ahs_key_borrow(x, &room);
        int found = ahs_map_find(t.u.m, key.u.s, &pos);
        ahs_release(key);
        return ahs_bool(found);
    }
    case AT_STR: {
        AStr *n = ahs_need_str(x, "Str.contains");
        return ahs_bool(ahs_memmem(t.u.s->data, t.u.s->len, n->data, n->len) != NULL);
    }
    default:
        ahs_no_method(t, "contains");
    }
}

AHS_FN AV ahs_m_index(AV t, AV x) {
    size_t k;
    if (t.tag != AT_LIST) ahs_no_method(t, "index");
    for (k = 0; k < t.u.l->len; k++)
        if (ahs_loose_eq(t.u.l->items[k], x)) return ahs_int((int64_t)k);
    return ahs_int(-1);
}

AHS_FN AV ahs_m_count(AV t, AV x) {
    int64_t n = 0;
    if (t.tag == AT_LIST) {
        size_t k;
        for (k = 0; k < t.u.l->len; k++)
            if (ahs_loose_eq(t.u.l->items[k], x)) n++;
        return ahs_int(n);
    }
    if (t.tag == AT_STR) {
        /* Occurrences that do not overlap; the empty text fits around every character. */
        AStr *needle = ahs_need_str(x, ".count()");
        const char *p = t.u.s->data, *end = p + t.u.s->len, *hit;
        if (!needle->len) return ahs_int((int64_t)utf8_count(p, t.u.s->len) + 1);
        while ((hit = ahs_memmem(p, (size_t)(end - p), needle->data, needle->len)) != NULL) {
            n++;
            p = hit + needle->len;
        }
        return ahs_int(n);
    }
    ahs_no_method(t, "count");
}

AHS_FN AV ahs_m_binary_search(AV t, AV x) {
    AList *l;
    size_t lo, hi, k;
    if (t.tag != AT_LIST) ahs_no_method(t, "binary_search");
    l = t.u.l;
    ahs_check_orderable(l->items, l->len, ".binary_search()");
    if (l->len) {
        AV probe[2];
        probe[0] = l->items[0];
        probe[1] = x;
        ahs_check_orderable(probe, 2, ".binary_search()");
    } else {
        ahs_check_orderable(&x, 1, ".binary_search()");
    }
    lo = 0;
    hi = l->len;
    while (lo < hi) {
        int c;
        k = lo + (hi - lo) / 2;
        c = ahs_total_order(l->items[k], x);
        if (c == 0) return ahs_int((int64_t)k);
        if (c < 0)
            lo = k + 1;
        else
            hi = k;
    }
    return ahs_int(-1);
}

AHS_FN AV ahs_m_slice(AV t, AV a, AV b) {
    size_t s, e, k, len;
    if (t.tag == AT_LIST) {
        AV out;
        len = t.u.l->len;
        ahs_slice_bound(a, len, 0, &s);
        ahs_slice_bound(b, len, len, &e);
        if (e < s) e = s;
        out = ahs_list_new(e - s);
        for (k = s; k < e; k++) ahs_list_push_move(out, ahs_retain(t.u.l->items[k]));
        out.u.l->tuple = t.u.l->tuple;
        return out;
    }
    if (t.tag == AT_STR) {
        size_t bs, be;
        len = ahs_str_chars(t.u.s);
        ahs_slice_bound(a, len, 0, &s);
        ahs_slice_bound(b, len, len, &e);
        if (e < s) e = s;
        bs = ahs_str_offset(t.u.s, s);
        be = bs + utf8_offset(t.u.s->data + bs, t.u.s->len - bs, e - s);
        return ahs_str_new(t.u.s->data + bs, be - bs);
    }
    ahs_no_method(t, "slice");
}

AHS_FN AV ahs_m_join(AV t, AV x) {
    if (t.tag == AT_LIST) {
        AStr *sep = ahs_need_str(x, ".join()");
        return ahs_render_join(t.u.l, sep->data, sep->len);
    }
    if (t.tag == AT_STR) {
        if (ahs_py_order && x.tag == AT_MAP) {
            AV keys = ahs_iter(x), out = ahs_render_join(keys.u.l, t.u.s->data, t.u.s->len);
            ahs_release(keys);
            return out;
        }
        if (x.tag != AT_LIST) ahs_fail("`.join()` expects a List, found %s", ahs_type_name(x));
        return ahs_render_join(x.u.l, t.u.s->data, t.u.s->len);
    }
    ahs_no_method(t, "join");
}

AHS_FN AV ahs_m_chars(AV t) {
    if (t.tag != AT_STR) ahs_no_method(t, "chars");
    return ahs_iter(t);
}

AHS_FN AV ahs_m_upper(AV t) {
    if (t.tag != AT_STR) ahs_no_method(t, "upper");
    return ahs_case_map(t.u.s, 1);
}

AHS_FN AV ahs_m_lower(AV t) {
    if (t.tag != AT_STR) ahs_no_method(t, "lower");
    return ahs_case_map(t.u.s, 0);
}

AHS_FN AV ahs_m_trim(AV t) {
    size_t s, e;
    if (t.tag != AT_STR) ahs_no_method(t, "trim");
    ahs_trim_bounds(t.u.s->data, t.u.s->len, &s, &e);
    return ahs_str_new(t.u.s->data + s, e - s);
}

/* Whether the character at `p` is white space, and its length in `*cl`: one byte of ASCII
   is answered without decoding. */
static inline __attribute__((always_inline)) int ahs_ws_at(const char *p, int *cl) {
    unsigned char b = (unsigned char)*p;
    if (b < 0x80) {
        *cl = 1;
        return b == 0x20 || (b >= 0x09 && b <= 0x0D);
    }
    return ahs_is_ws(utf8_decode(p, cl));
}

static AV ahs_split_ws(AStr *s) {
    AV out = ahs_list_new(4);
    size_t k = 0;
    while (k < s->len) {
        int cl;
        size_t start;
        while (k < s->len && ahs_ws_at(s->data + k, &cl)) k += (size_t)cl;
        if (k >= s->len) break;
        start = k;
        while (k < s->len && !ahs_ws_at(s->data + k, &cl)) k += (size_t)cl;
        ahs_list_push_move(out, ahs_str_new(s->data + start, k - start));
    }
    return out;
}

/* The text a `for w in text.split():` walks (docs/DESIGN_V203.md), held for the loop. */
AHS_FN AV ahs_split_src(AV t) {
    if (t.tag != AT_STR) ahs_no_method(t, "split");
    return ahs_retain(t);
}

/* The next word of `s` from byte `*pos`, as `ahs_split_ws` cuts them; 0 past the last. */
AHS_FN int ahs_split_next(AStr *s, size_t *pos, AV *out) {
    size_t k = *pos, start;
    int cl;
    while (k < s->len && ahs_ws_at(s->data + k, &cl)) k += (size_t)cl;
    if (k >= s->len) {
        *pos = k;
        return 0;
    }
    start = k;
    while (k < s->len && !ahs_ws_at(s->data + k, &cl)) k += (size_t)cl;
    *out = ahs_str_new(s->data + start, k - start);
    *pos = k;
    return 1;
}

AHS_FN AV ahs_m_split0(AV t) {
    if (t.tag != AT_STR) ahs_no_method(t, "split");
    return ahs_split_ws(t.u.s);
}

AHS_FN AV ahs_m_split(AV t, AV sepv) {
    AStr *s, *sep;
    AV out;
    size_t k = 0;
    if (t.tag != AT_STR) ahs_no_method(t, "split");
    s = t.u.s;
    sep = ahs_need_str(sepv, "Str.split");
    if (sep->len == 0 && ahs_py_order) ahs_fail("ValueError: empty separator");
    if (sep->len == 0) return ahs_split_ws(s);
    out = ahs_list_new(4);
    while (1) {
        const char *hit = ahs_memmem(s->data + k, s->len - k, sep->data, sep->len);
        if (!hit) {
            ahs_list_push_move(out, ahs_str_new(s->data + k, s->len - k));
            break;
        }
        ahs_list_push_move(out, ahs_str_new(s->data + k, (size_t)(hit - (s->data + k))));
        k = (size_t)(hit - s->data) + sep->len;
    }
    return out;
}

AHS_FN AV ahs_m_lines(AV t) {
    AStr *s;
    AV out;
    size_t k = 0;
    if (t.tag != AT_STR) ahs_no_method(t, "lines");
    s = t.u.s;
    out = ahs_list_new(4);
    while (k < s->len) {
        const char *nl = memchr(s->data + k, '\n', s->len - k);
        size_t end = nl ? (size_t)(nl - s->data) : s->len, stop = end;
        if (stop > k && s->data[stop - 1] == '\r') stop--;
        ahs_list_push_move(out, ahs_str_new(s->data + k, stop - k));
        k = nl ? end + 1 : s->len;
    }
    return out;
}

AHS_FN AV ahs_m_replace(AV t, AV fromv, AV tov) {
    AStr *s, *from, *to;
    SB b = {NULL, 0, 0};
    size_t k = 0;
    if (t.tag != AT_STR) ahs_no_method(t, "replace");
    s = t.u.s;
    from = ahs_need_str(fromv, ".replace()");
    to = ahs_need_str(tov, ".replace()");
    if (from->len == 0 && ahs_py_order) {
        /* Python puts `to` before every character and at the end. */
        sb_put(&b, to->data, to->len);
        while (k < s->len) {
            size_t step = (size_t)utf8_len((unsigned char)s->data[k]);
            sb_put(&b, s->data + k, step);
            sb_put(&b, to->data, to->len);
            k += step;
        }
        return sb_finish(&b);
    }
    if (from->len == 0) ahs_fail("`.replace()` needs a non-empty pattern");
    while (1) {
        const char *hit = ahs_memmem(s->data + k, s->len - k, from->data, from->len);
        if (!hit) {
            sb_put(&b, s->data + k, s->len - k);
            break;
        }
        sb_put(&b, s->data + k, (size_t)(hit - (s->data + k)));
        sb_put(&b, to->data, to->len);
        k = (size_t)(hit - s->data) + from->len;
    }
    {
        /* The interpreter's limit and words: characters of the result. */
        size_t count = utf8_count(b.p ? b.p : "", b.len);
        if (count > AHS_MAX_BUILT) {
            free(b.p);
            ahs_fail("`.replace()` would build %zu elements (limit %zu)", count, AHS_MAX_BUILT);
        }
    }
    return sb_finish(&b);
}

AHS_FN AV ahs_m_ends_with(AV t, AV x);

AHS_FN AV ahs_m_starts_with(AV t, AV x) {
    AStr *p;
    if (t.tag != AT_STR) ahs_no_method(t, "starts_with");
    /* `name.startswith((".", "_"))`: any of a tuple's texts, as the interpreter has it. */
    if (x.tag == AT_LIST && x.u.l->tuple) {
        size_t k;
        int found = 0;
        for (k = 0; k < x.u.l->len; k++)
            if (ahs_m_starts_with(t, x.u.l->items[k]).u.b) found = 1;
        return ahs_bool(found);
    }
    p = ahs_need_str(x, ".starts_with()");
    return ahs_bool(p->len <= t.u.s->len && !memcmp(t.u.s->data, p->data, p->len));
}

AHS_FN AV ahs_m_ends_with(AV t, AV x) {
    AStr *p;
    if (t.tag != AT_STR) ahs_no_method(t, "ends_with");
    if (x.tag == AT_LIST && x.u.l->tuple) {
        size_t k;
        int found = 0;
        for (k = 0; k < x.u.l->len; k++)
            if (ahs_m_ends_with(t, x.u.l->items[k]).u.b) found = 1;
        return ahs_bool(found);
    }
    p = ahs_need_str(x, ".ends_with()");
    return ahs_bool(p->len <= t.u.s->len &&
                    !memcmp(t.u.s->data + t.u.s->len - p->len, p->data, p->len));
}

AHS_FN AV ahs_m_find(AV t, AV x) {
    AStr *n;
    const char *hit;
    if (t.tag != AT_STR) ahs_no_method(t, "find");
    n = ahs_need_str(x, ".find()");
    hit = ahs_memmem(t.u.s->data, t.u.s->len, n->data, n->len);
    if (!hit) return ahs_int(-1);
    return ahs_int((int64_t)utf8_count(t.u.s->data, (size_t)(hit - t.u.s->data)));
}

AHS_FN AV ahs_m_repeat(AV t, AV n) {
    if (t.tag != AT_STR) ahs_no_method(t, "repeat");
    return ahs_repeat_str(t.u.s, n);
}

/* Mutating list methods on the place `*slot`. */
static AList *ahs_mut_list(AV *slot, const char *m) {
    if (slot->tag != AT_LIST) {
        const char *hint = "";
        if (slot->tag == AT_STR && !strcmp(m, "reverse")) hint = " (use `reversed(text)` for strings)";
        if (slot->tag == AT_STR && !strcmp(m, "sort")) hint = " (use `sorted(text)` for strings)";
        ahs_fail("Method `.%s()` needs a List, found %s%s", m, ahs_type_name(*slot), hint);
    }
    ahs_own(slot);
    return slot->u.l;
}

AHS_FN AV ahs_mm_push(AV *slot, AV x) {
    ahs_mut_list(slot, "push");
    ahs_list_push_move(*slot, ahs_retain(x));
    return ahs_unit();
}

AHS_FN AV ahs_mm_pop(AV *slot) {
    AList *l = ahs_mut_list(slot, "pop");
    if (!l->len) ahs_fail(ahs_py_order ? "IndexError: pop from empty list" : "`.pop()` from an empty list");
    return l->items[--l->len];
}

/* `xs.pop(i)`: removes and returns the element at `i` (`-1` is the last one). */
AHS_FN AV ahs_mm_remove(AV *slot, AV x);

AHS_FN AV ahs_mm_pop_at(AV *slot, AV i) {
    AList *l;
    /* Python's `d.pop(key)` of a map the reader could not tell was one. */
    if (slot->tag == AT_MAP && ahs_py_order) {
        AV out = ahs_index(*slot, i);
        ahs_mm_remove(slot, i);
        return out;
    }
    l = ahs_mut_list(slot, "pop");
    if (ahs_py_order && i.tag == AT_INT) {
        long long at = i.u.i < 0 ? i.u.i + (long long)l->len : i.u.i;
        if (at < 0 || at >= (long long)l->len)
            ahs_fail(l->len ? "IndexError: pop index out of range" : "IndexError: pop from empty list");
    }
    size_t pos = ahs_resolve_index(i, l->len, "List");
    AV out = l->items[pos];
    if (pos == 0) {
        /* The front: the list starts one slot later, and nothing moves. */
        l->items++;
        l->off++;
        l->cap--;
        l->len--;
        return out;
    }
    memmove(l->items + pos, l->items + pos + 1, sizeof(AV) * (l->len - pos - 1));
    l->len--;
    return out;
}

/* Python's `a < b` as `heapq` uses it: lists element by element, then by length (stdlib.rs,
   `heap_less`). */
static int ahs_heap_less(AV a, AV b) {
    if (a.tag == AT_LIST && b.tag == AT_LIST) {
        size_t n = a.u.l->len < b.u.l->len ? a.u.l->len : b.u.l->len, i;
        for (i = 0; i < n; i++) {
            if (ahs_heap_less(a.u.l->items[i], b.u.l->items[i])) return 1;
            if (ahs_heap_less(b.u.l->items[i], a.u.l->items[i])) return 0;
        }
        return a.u.l->len < b.u.l->len;
    }
    return ahs_cmp(AHS_LT, a, b).u.b;
}

/* `heapq.heappush(h, v)` and `heapq.heappop(h)` (stdlib.rs, `heap_step`). */
AHS_FN AV ahs_mm_heappush(AV *slot, AV x) {
    AList *l;
    size_t i;
    if (slot->tag != AT_LIST) ahs_fail("`heapq.heappush` needs a list, found %s", ahs_type_name(*slot));
    ahs_mut_list(slot, "heappush");
    ahs_list_push_move(*slot, ahs_retain(x));
    l = slot->u.l;
    i = l->len - 1;
    while (i > 0) {
        size_t p = (i - 1) / 2;
        if (ahs_heap_less(l->items[i], l->items[p])) {
            AV t = l->items[i];
            l->items[i] = l->items[p];
            l->items[p] = t;
            i = p;
        } else {
            break;
        }
    }
    return ahs_unit();
}

AHS_FN AV ahs_mm_heappop(AV *slot) {
    AList *l;
    AV top, last;
    size_t n, i = 0;
    if (slot->tag != AT_LIST) ahs_fail("`heapq.heappop` needs a list, found %s", ahs_type_name(*slot));
    l = ahs_mut_list(slot, "heappop");
    if (!l->len) ahs_fail("`heapq.heappop` from an empty list");
    last = l->items[--l->len];
    n = l->len;
    if (n == 0) return last;
    top = l->items[0];
    l->items[0] = last;
    for (;;) {
        size_t lc = 2 * i + 1, rc = lc + 1, m = i;
        AV t;
        if (lc < n && ahs_heap_less(l->items[lc], l->items[m])) m = lc;
        if (rc < n && ahs_heap_less(l->items[rc], l->items[m])) m = rc;
        if (m == i) break;
        t = l->items[i];
        l->items[i] = l->items[m];
        l->items[m] = t;
        i = m;
    }
    return top;
}

/* Lists this long or longer make room before their front when something goes in there. */
#define AHS_FRONT_ROOM_MIN 32

/* `xs.insert(i, v)`: `v` goes before position `i`, which is clamped to the list. */
AHS_FN AV ahs_mm_insert(AV *slot, AV i, AV x) {
    AList *l = ahs_mut_list(slot, "insert");
    int64_t len = (int64_t)l->len, pos;
    AV moved;
    if (i.tag != AT_INT)
        ahs_fail("`.insert()` position must be an integer, found %s", ahs_type_name(i));
    pos = i.u.i < 0 ? (i.u.i < -len ? 0 : len + i.u.i) : (i.u.i > len ? len : i.u.i);
    if (pos == 0 && !l->off && len >= AHS_FRONT_ROOM_MIN) {
        /* No room before the front: the items move once into a new allocation with as many
           free slots before them as there are items, so the next inserts at the front cost
           nothing until that room is used up (each move pays for as many inserts). */
        size_t front = (size_t)len;
        AV *base = (AV *)ahs_alloc(sizeof(AV) * (front + l->cap));
        memcpy(base + front, l->items, sizeof(AV) * (size_t)len);
        free(l->items);
        l->items = base + front;
        l->off = front;
    }
    if (pos == 0 && l->off) {
        /* Room that `pop(0)` left before the front: the list starts one slot earlier. */
        if (l->len + 1 > AHS_MAX_BUILT) ahs_fail("List would exceed %zu elements", AHS_MAX_BUILT);
        l->items--;
        l->off--;
        l->cap++;
        l->len++;
        l->items[0] = ahs_retain(x);
        return ahs_unit();
    }
    ahs_list_push_move(*slot, ahs_retain(x));
    l = slot->u.l;
    moved = l->items[len];
    memmove(l->items + pos + 1, l->items + pos, sizeof(AV) * (size_t)(len - pos));
    l->items[pos] = moved;
    return ahs_unit();
}

/* `xs.remove(v)` drops the first element equal to `v`; `m.remove(k)` drops the key `k`. */
AHS_FN AV ahs_mm_remove(AV *slot, AV x) {
    size_t k, pos;
    if (slot->tag == AT_MAP) {
        AV key = ahs_key_owned(x);
        AMap *m;
        if (!ahs_map_find(slot->u.m, key.u.s, &pos)) ahs_key_missing(key);
        ahs_release(key);
        ahs_own(slot);
        m = slot->u.m;
        if (m->len <= AHS_MAP_KEEP_ORDER || !m->idx || ahs_py_order) {
            ahs_release(m->keys[pos]);
            ahs_release(m->vals[pos]);
            memmove(m->keys + pos, m->keys + pos + 1, sizeof(AV) * (m->len - pos - 1));
            memmove(m->vals + pos, m->vals + pos + 1, sizeof(AV) * (m->len - pos - 1));
            m->len--;
            m->gone++;
            /* The positions after `pos` moved: the table is built again when next needed. */
            free(m->idx);
            m->idx = NULL;
            m->idx_cap = 0;
        } else {
            ahs_map_take(m, pos);
        }
        return ahs_unit();
    }
    if (slot->tag != AT_LIST)
        ahs_fail("Method `.remove()` needs a List or Map, found %s", ahs_type_name(*slot));
    for (k = 0; k < slot->u.l->len; k++)
        if (ahs_loose_eq(slot->u.l->items[k], x)) break;
    if (k == slot->u.l->len) ahs_fail("`.remove()`: value not found in list");
    {
        AList *l;
        ahs_own(slot);
        l = slot->u.l;
        ahs_release(l->items[k]);
        memmove(l->items + k, l->items + k + 1, sizeof(AV) * (l->len - k - 1));
        l->len--;
    }
    return ahs_unit();
}

AHS_FN AV ahs_mm_sort(AV *slot) {
    AList *l = ahs_mut_list(slot, "sort");
    AV *tmp;
    ahs_check_orderable(l->items, l->len, "sort");
    tmp = (AV *)ahs_alloc(sizeof(AV) * (l->len ? l->len : 1));
    ahs_sort_items(l->items, tmp, l->len);
    free(tmp);
    return ahs_unit();
}

/* `s.__merge(t)` and `s.__assign(t)` of two sets (stdlib.rs, `MERGE` and `ASSIGN`): each
   member of `t` put in `s` itself, `s` emptied first for `__assign`. */
AHS_FN AV ahs_mm_clear(AV *slot);
AHS_FN AV ahs_mm_merge(AV *slot, AV other, int assign) {
    size_t i;
    if (slot->tag != AT_MAP || other.tag != AT_MAP) return ahs_unit();
    if (assign) ahs_mm_clear(slot);
    ahs_own(slot);
    for (i = 0; i < other.u.m->len; i++) ahs_map_set(*slot, other.u.m->keys[i], other.u.m->vals[i]);
    return ahs_unit();
}

/* Python's `xs.clear()` of a list, map or set held by a name (stdlib.rs, `CLEAR`): every
   item taken out in place; a map keeps its kind and starts again as a new one would. */
AHS_FN AV ahs_mm_clear(AV *slot) {
    size_t i;
    if (slot->tag == AT_MAP) {
        AMap *m;
        ahs_own(slot);
        m = slot->u.m;
        for (i = 0; i < m->len; i++) {
            ahs_release(m->keys[i]);
            ahs_release(m->vals[i]);
        }
        m->len = 0;
        free(m->idx);
        m->idx = NULL;
        m->idx_cap = 0;
        m->sorted = 1;
        m->settled = 0;
        m->room = 8;
        m->gone = 0;
        return ahs_unit();
    }
    if (slot->tag == AT_LIST) {
        AList *l;
        if (slot->u.l->tuple) ahs_fail("AttributeError: 'tuple' object has no attribute 'clear'");
        l = ahs_mut_list(slot, "clear");
        for (i = 0; i < l->len; i++) ahs_release(l->items[i]);
        l->len = 0;
        return ahs_unit();
    }
    ahs_fail("`clear` needs a list, a set or a map, found %s", ahs_type_name(*slot));
    return ahs_unit();
}

AHS_FN AV ahs_mm_reverse(AV *slot) {
    AList *l = ahs_mut_list(slot, "reverse");
    size_t i = 0, j = l->len;
    while (j > i + 1) {
        AV t = l->items[i];
        l->items[i++] = l->items[--j];
        l->items[j] = t;
    }
    return ahs_unit();
}

/* ---------------------------------------------------------------- the program's stack */

/* The program runs on a thread whose stack holds AHS_MAX_CALL_DEPTH nested calls of large
 * functions; a main thread has 1 MiB on Windows and usually 8 MiB elsewhere. The size is
 * address space, used only as far as the program nests. If no such thread can be made, the
 * program runs on the main thread. */
#define AHS_STACK_BYTES ((size_t)256 << 20)
static int (*ahs_entry)(void);
static void ahs_par_thread_done(void);
#ifdef _WIN32
__declspec(dllimport) void *__stdcall CreateThread(void *, size_t,
                                                   unsigned long(__stdcall *)(void *), void *,
                                                   unsigned long, unsigned long *);
__declspec(dllimport) unsigned long __stdcall WaitForSingleObject(void *, unsigned long);
__declspec(dllimport) int __stdcall GetExitCodeThread(void *, unsigned long *);
static unsigned long __stdcall ahs_thread(void *arg) {
    unsigned long code;
    (void)arg;
    code = (unsigned long)ahs_entry();
    ahs_par_thread_done();
    return code;
}
AHS_FN int ahs_run_on_big_stack(int (*entry)(void)) {
    void *thread;
    unsigned long code = 1;
    ahs_entry = entry;
    /* 0x00010000: the size is the stack's reservation. */
    thread = CreateThread(NULL, AHS_STACK_BYTES, ahs_thread, NULL, 0x00010000UL, NULL);
    if (!thread) return entry();
    WaitForSingleObject(thread, 0xFFFFFFFFUL);
    GetExitCodeThread(thread, &code);
    return (int)code;
}
#else
#include <pthread.h>
static void *ahs_thread(void *arg) {
    int code;
    (void)arg;
    code = ahs_entry();
    ahs_par_thread_done();
    return (void *)(intptr_t)code;
}
AHS_FN int ahs_run_on_big_stack(int (*entry)(void)) {
    pthread_attr_t attr;
    pthread_t thread;
    void *code = NULL;
    ahs_entry = entry;
    if (pthread_attr_init(&attr) != 0) return entry();
    if (pthread_attr_setstacksize(&attr, AHS_STACK_BYTES) != 0 ||
        pthread_create(&thread, &attr, ahs_thread, NULL) != 0) {
        pthread_attr_destroy(&attr);
        return entry();
    }
    pthread_attr_destroy(&attr);
    pthread_join(thread, &code);
    return (int)(intptr_t)code;
}
#endif

/* ---------------------------------------------------------------- every core */

/* A comprehension whose elements are worked out by a function of the program that changes
 * nothing (docs/DESIGN_V79.md). `fn(ctx, i, &out)` works out element `i`: it returns 1 and
 * an owned value when the element is kept, 0 when its condition leaves it out. The first
 * elements run here while the clock is read; when what is left would take a few
 * milliseconds, threads take the rest in blocks. Results come back in element order. When an
 * element fails on a thread, the elements before it are kept and the rest is worked out
 * here, one by one, so the error is the one a single thread meets, where it meets it. */
typedef int (*AhsParFn)(void *ctx, size_t i, AV *out);

#if AHS_PAR_OK
#ifdef _WIN32
__declspec(dllimport) unsigned long __stdcall GetActiveProcessorCount(unsigned short);
__declspec(dllimport) int __stdcall CloseHandle(void *);
#else
#include <unistd.h>
#endif
#endif

typedef struct {
    AhsParFn fn;
    void *ctx;
    size_t n, from, block;
    /* `out` and `keep` hold element `i` at `i - off`. */
    size_t off;
    AV *out;
    unsigned char *keep;
    size_t next; /* blocks taken (atomic) */
    size_t fail; /* the first element that failed, `n` when none (atomic) */
    int depth;
} AhsParJob;

static int ahs_par_threads(void) {
#if AHS_PAR_OK
    static int threads = 0;
    if (!threads) {
        const char *t = getenv("AHSARE_THREADS");
        long n = t && t[0] ? strtol(t, NULL, 10) : 0;
        if (n <= 0) {
#ifdef _WIN32
            n = (long)GetActiveProcessorCount(0xFFFF);
#else
            n = sysconf(_SC_NPROCESSORS_ONLN);
#endif
        }
        if (n < 1) n = 1;
        if (n > 64) n = 64;
        threads = (int)n;
    }
    return threads;
#else
    return 1;
#endif
}

/* `AHSARE_PAR_EAGER=1`: threads take every comprehension at once (for tests). */
static int ahs_par_eager(void) {
    static int eager = -1;
    if (eager < 0) {
        const char *e = getenv("AHSARE_PAR_EAGER");
        eager = e && e[0] == '1';
    }
    return eager;
}

static void ahs_par_note_fail(AhsParJob *j, size_t i) {
    size_t seen = __atomic_load_n(&j->fail, __ATOMIC_ACQUIRE);
    while (i < seen &&
           !__atomic_compare_exchange_n(&j->fail, &seen, i, 0, __ATOMIC_ACQ_REL, __ATOMIC_ACQUIRE)) {
    }
}

static void ahs_par_block(AhsParJob *j, size_t lo, size_t hi) {
    AhsTry h;
    volatile size_t i = lo;
    ahs_try_enter(&h, 0);
    if (setjmp(h.jb)) {
        ahs_release(h.err);
        ahs_par_note_fail(j, i);
        return;
    }
    for (; i < hi; i++) j->keep[i - j->off] = (unsigned char)j->fn(j->ctx, i, &j->out[i - j->off]);
    ahs_try_top = h.prev;
}

static void ahs_par_work(AhsParJob *j) {
    ahs_in_worker = 1;
    ahs_call_depth = j->depth;
    for (;;) {
        size_t b = __atomic_fetch_add(&j->next, 1, __ATOMIC_RELAXED);
        size_t lo = j->from + b * j->block, hi;
        if (lo >= j->n || lo > __atomic_load_n(&j->fail, __ATOMIC_ACQUIRE)) break;
        hi = lo + j->block < j->n ? lo + j->block : j->n;
        ahs_par_block(j, lo, hi);
    }
}

/* What a worker thread made for itself, given back when it ends. */
static void ahs_par_thread_done(void) {
    free(ahs_roots);
    ahs_roots = NULL;
    ahs_roots_len = ahs_roots_cap = 0;
    free(ahs_key_enc_room.p);
    ahs_key_enc_room.p = NULL;
    free(ahs_key_scratch);
    ahs_key_scratch = NULL;
}

#if AHS_PAR_OK
/* Worker threads kept between jobs (docs/DESIGN_V155.md): a job wakes the threads already
   there instead of starting new ones, which costs a program that spreads many small jobs
   (a row of a table at a time) far less. Each job still finds a worker as a new thread did:
   no try frame, no roots, nothing raised, and what it made for itself is given back at the
   end of the job. */
#ifdef _WIN32
typedef struct { void *p; } AhsSrw;
__declspec(dllimport) void __stdcall AcquireSRWLockExclusive(AhsSrw *);
__declspec(dllimport) void __stdcall ReleaseSRWLockExclusive(AhsSrw *);
__declspec(dllimport) int __stdcall SleepConditionVariableSRW(AhsSrw *, AhsSrw *, unsigned long, unsigned long);
__declspec(dllimport) void __stdcall WakeAllConditionVariable(AhsSrw *);
static AhsSrw ahs_pool_mu, ahs_pool_wake, ahs_pool_idle;
#define AHS_POOL_LOCK() AcquireSRWLockExclusive(&ahs_pool_mu)
#define AHS_POOL_UNLOCK() ReleaseSRWLockExclusive(&ahs_pool_mu)
#define AHS_POOL_WAIT(c) SleepConditionVariableSRW(&(c), &ahs_pool_mu, 0xFFFFFFFFUL, 0)
#define AHS_POOL_WAKE(c) WakeAllConditionVariable(&(c))
#else
static pthread_mutex_t ahs_pool_mu = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t ahs_pool_wake = PTHREAD_COND_INITIALIZER;
static pthread_cond_t ahs_pool_idle = PTHREAD_COND_INITIALIZER;
#define AHS_POOL_LOCK() pthread_mutex_lock(&ahs_pool_mu)
#define AHS_POOL_UNLOCK() pthread_mutex_unlock(&ahs_pool_mu)
#define AHS_POOL_WAIT(c) pthread_cond_wait(&(c), &ahs_pool_mu)
#define AHS_POOL_WAKE(c) pthread_cond_broadcast(&(c))
#endif
static AHS_TLS int ahs_par_inside;
static AhsParJob *ahs_pool_job;
static unsigned long ahs_pool_gen;
static int ahs_pool_made, ahs_pool_want, ahs_pool_busy;

static inline void ahs_pool_pause(void) {
#if defined(__x86_64__) || defined(__i386__)
    __builtin_ia32_pause();
#elif defined(__aarch64__)
    __asm__ __volatile__("yield");
#endif
}

/* One job on a kept worker, from the state a new thread would start with. */
static void ahs_pool_run(AhsParJob *job) {
#if defined(AHS_TLS_SLOW)
    AhsHot mine;
    memset(&mine, 0, sizeof mine);
    ahs_hot_mine = &mine;
#endif
    ahs_try_top = NULL;
    ahs_roots_len = 0;
    ahs_raising_user = 0;
    ahs_par_inside = 0;
    ahs_par_work(job);
    ahs_par_thread_done();
    ahs_key_scratch_cap = 0;
    ahs_key_enc_room.len = ahs_key_enc_room.cap = 0;
#if defined(AHS_TLS_SLOW)
    ahs_hot_mine = NULL;
#endif
}

#ifdef _WIN32
static unsigned long __stdcall ahs_par_thread(void *arg) {
#else
static void *ahs_par_thread(void *arg) {
#endif
    unsigned long seen = (unsigned long)(uintptr_t)arg;
    for (;;) {
        AhsParJob *job;
        int spin;
        /* A job often follows the last one closely (the next row of a table): look for it a
           little while before sleeping, so waking costs nothing then. */
        for (spin = 0; spin < 4000 && __atomic_load_n(&ahs_pool_gen, __ATOMIC_ACQUIRE) == seen; spin++)
            ahs_pool_pause();
        AHS_POOL_LOCK();
        while (ahs_pool_gen == seen || ahs_pool_want == 0) {
            seen = ahs_pool_want == 0 ? ahs_pool_gen : seen;
            AHS_POOL_WAIT(ahs_pool_wake);
        }
        seen = ahs_pool_gen;
        ahs_pool_want--;
        job = ahs_pool_job;
        AHS_POOL_UNLOCK();
        ahs_pool_run(job);
        AHS_POOL_LOCK();
        if (__atomic_sub_fetch(&ahs_pool_busy, 1, __ATOMIC_ACQ_REL) == 0) AHS_POOL_WAKE(ahs_pool_idle);
        AHS_POOL_UNLOCK();
    }
#ifdef _WIN32
    return 0;
#else
    return NULL;
#endif
}
#endif

/* Runs the job on `threads` threads (this one among them); 0 when no thread could start. */
static int ahs_par_spread(AhsParJob *j, int threads) {
#if AHS_PAR_OK
    int k, made = 0;
    int saved_depth = ahs_call_depth;
    AhsTry *saved_try = ahs_try_top;
    size_t saved_roots = ahs_roots_len;
    /* The one-character texts are made on first use: all of them now, before threads read. */
    for (k = 0; k < 128; k++) {
        char c = (char)k;
        (void)ahs_str_char(&c, 1);
    }
#if defined(AHS_TLS_SLOW)
    /* This thread's values while threads work: a copy, taken back afterwards. */
    AhsHot mine = ahs_hot_main;
    ahs_hot_mine = &mine;
#endif
    ahs_par_on = 1;
    /* Workers that are missing are started once and kept; the job then wakes `made` of them. */
    AHS_POOL_LOCK();
    while (ahs_pool_made < threads - 1 && ahs_pool_made < 63) {
#ifdef _WIN32
        void *h = CreateThread(NULL, AHS_STACK_BYTES, ahs_par_thread,
                               (void *)(uintptr_t)ahs_pool_gen, 0x00010000UL, NULL);
        if (!h) break;
        CloseHandle(h);
#else
        pthread_t th;
        pthread_attr_t attr;
        if (pthread_attr_init(&attr) != 0) break;
        if (pthread_attr_setstacksize(&attr, AHS_STACK_BYTES) != 0 ||
            pthread_attr_setdetachstate(&attr, PTHREAD_CREATE_DETACHED) != 0 ||
            pthread_create(&th, &attr, ahs_par_thread, (void *)(uintptr_t)ahs_pool_gen) != 0) {
            pthread_attr_destroy(&attr);
            break;
        }
        pthread_attr_destroy(&attr);
#endif
        ahs_pool_made++;
    }
    made = ahs_pool_made < threads - 1 ? ahs_pool_made : threads - 1;
    if (!made) {
        AHS_POOL_UNLOCK();
        ahs_par_on = 0;
        return 0;
    }
    ahs_pool_job = j;
    ahs_pool_want = made;
    __atomic_store_n(&ahs_pool_busy, made, __ATOMIC_RELAXED);
    __atomic_store_n(&ahs_pool_gen, ahs_pool_gen + 1, __ATOMIC_RELEASE);
    AHS_POOL_WAKE(ahs_pool_wake);
    AHS_POOL_UNLOCK();
    /* This thread works too, as a worker, and is itself again afterwards. */
    ahs_try_top = NULL;
    ahs_par_work(j);
    ahs_in_worker = 0;
    {
        int spin;
        for (spin = 0; spin < 20000 && __atomic_load_n(&ahs_pool_busy, __ATOMIC_ACQUIRE) > 0; spin++)
            ahs_pool_pause();
    }
    AHS_POOL_LOCK();
    while (ahs_pool_busy > 0) AHS_POOL_WAIT(ahs_pool_idle);
    AHS_POOL_UNLOCK();
    ahs_par_on = 0;
#if defined(AHS_TLS_SLOW)
    ahs_hot_main.roots = mine.roots;
    ahs_hot_main.roots_cap = mine.roots_cap;
#endif
    ahs_call_depth = saved_depth;
    ahs_try_top = saved_try;
    ahs_roots_len = saved_roots;
    return 1;
#else
    (void)j;
    (void)threads;
    (void)ahs_par_work;
    return 0;
#endif
}

static AHS_TLS int ahs_par_inside = 0;

/* Two calls of a function that calls itself, side by side (docs/DESIGN_V184.md): in the top
   levels of the recursion, the first call goes to a thread kept for it when one is idle, and
   this thread makes the second. A thread that hands over a call only hands it to a thread
   idle for it, so it never waits on itself, and the call it hands over may hand over calls
   in turn. Threads read only values `ahs_par_ready_all` allows (docs/DESIGN_V191.md); a
   call that fails makes the statement run as written, for its own error. On macOS, where a
   thread's own values are reached through a call (docs/DESIGN_V117.md), each thread kept for
   calls has its values of its own, and the program's thread a copy of its own while calls
   go side by side, taken back afterwards, as for a comprehension. */
#if AHS_PAR_OK
#define AHS_FORK_OK 1
#else
#define AHS_FORK_OK 0
#endif
/* The levels of the recursion where calls go side by side. */
#define AHS_FORK_DEPTH 24
/* Two calls that took less than this, in nanoseconds, are made one after the other at that
   place and level from then on. */
#define AHS_FORK_SHORT_NS 200000

/* Set on a thread that takes part in calls side by side: it may hand over calls itself. */
static AHS_TLS int ahs_fork_mine __attribute__((unused)) = 0;

#if AHS_FORK_OK
typedef struct {
    AhsParFn fn;
    void *ctx;
    AV out;
    int ok, depth, done;
} AhsForkTask;
#ifdef _WIN32
static AhsSrw ahs_fork_mu, ahs_fork_cv;
#define AHS_FORK_LOCK() AcquireSRWLockExclusive(&ahs_fork_mu)
#define AHS_FORK_UNLOCK() ReleaseSRWLockExclusive(&ahs_fork_mu)
#define AHS_FORK_WAIT(c) SleepConditionVariableSRW(&(c), &ahs_fork_mu, 0xFFFFFFFFUL, 0)
#define AHS_FORK_WAKE(c) WakeAllConditionVariable(&(c))
#else
static pthread_mutex_t ahs_fork_mu = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t ahs_fork_cv = PTHREAD_COND_INITIALIZER;
#define AHS_FORK_LOCK() pthread_mutex_lock(&ahs_fork_mu)
#define AHS_FORK_UNLOCK() pthread_mutex_unlock(&ahs_fork_mu)
#define AHS_FORK_WAIT(c) pthread_cond_wait(&(c), &ahs_fork_mu)
#define AHS_FORK_WAKE(c) pthread_cond_broadcast(&(c))
#endif
static AhsForkTask *ahs_fork_q[64];
static int ahs_fork_qn, ahs_fork_idle, ahs_fork_made, ahs_fork_active;

/* The time the program has used, in nanoseconds, as the comprehensions read it. */
static int64_t ahs_fork_now(void) {
    clock_t c = clock();
    return c == (clock_t)-1 ? 0 : (int64_t)((double)c * 1e9 / CLOCKS_PER_SEC);
}

/* One call, under a handler of its own: 0 when it fails. */
static int ahs_fork_side(AhsParFn fn, void *ctx, size_t side, AV *out) {
    AhsTry h;
    ahs_try_enter(&h, 0);
    if (setjmp(h.jb)) {
        ahs_release(h.err);
        return 0;
    }
    (void)fn(ctx, side, out);
    ahs_try_top = h.prev;
    return 1;
}

#ifdef _WIN32
static unsigned long __stdcall ahs_fork_thread(void *arg) {
#else
static void *ahs_fork_thread(void *arg) {
#endif
    (void)arg;
#if defined(AHS_TLS_SLOW)
    AhsHot own;
    memset(&own, 0, sizeof own);
    ahs_hot_mine = &own;
#endif
    ahs_in_worker = 1;
    ahs_fork_mine = 1;
    for (;;) {
        AhsForkTask *task;
        AHS_FORK_LOCK();
        while (ahs_fork_qn == 0) AHS_FORK_WAIT(ahs_fork_cv);
        task = ahs_fork_q[--ahs_fork_qn];
        AHS_FORK_UNLOCK();
        /* As a new thread would start. */
        ahs_try_top = NULL;
        ahs_roots_len = 0;
        ahs_raising_user = 0;
        ahs_par_inside = 0;
        ahs_call_depth = task->depth;
        task->ok = ahs_fork_side(task->fn, task->ctx, 0, &task->out);
        ahs_par_thread_done();
        ahs_key_scratch_cap = 0;
        ahs_key_enc_room.len = ahs_key_enc_room.cap = 0;
        AHS_FORK_LOCK();
        __atomic_store_n(&task->done, 1, __ATOMIC_RELEASE);
        ahs_fork_idle++;
        AHS_FORK_WAKE(ahs_fork_cv);
        AHS_FORK_UNLOCK();
    }
#ifdef _WIN32
    return 0;
#else
    return NULL;
#endif
}
#endif

/* Whether two calls may go side by side here: threads allowed, a level near the top of the
   recursion, no comprehension spread meanwhile, and not a place where they proved short. */
AHS_FN int ahs_fork_try(unsigned char *small) {
#if AHS_FORK_OK
    int depth = ahs_call_depth;
    if (depth < 0 || depth > AHS_FORK_DEPTH) return 0;
    if (ahs_in_worker && !ahs_fork_mine) return 0;
    if (__atomic_load_n(&small[depth], __ATOMIC_RELAXED)) return 0;
    return ahs_par_threads() > 1;
#else
    (void)small;
    return 0;
#endif
}

/* `fn` for sides 0 and 1, side by side when a thread is idle for side 0: 1 with both in
   `out`, 0 when one failed. */
AHS_FN int ahs_fork_two(AhsParFn fn, void *ctx, AV out[2], unsigned char *small) {
#if AHS_FORK_OK
    AhsForkTask task;
    int queued = 0, here, saved_worker = ahs_in_worker, saved_mine = ahs_fork_mine, first = 0;
#if defined(AHS_TLS_SLOW)
    /* This thread's values while calls go side by side: a copy, taken back afterwards. */
    AhsHot mine;
#endif
    int depth = ahs_call_depth;
    AhsTry *saved_try = ahs_try_top;
    size_t saved_roots = ahs_roots_len;
    int64_t began = ahs_fork_now();
    task.fn = fn;
    task.ctx = ctx;
    task.out.tag = AT_UNIT;
    task.ok = 0;
    task.depth = depth;
    task.done = 0;
    AHS_FORK_LOCK();
    if (ahs_fork_idle == 0 && ahs_fork_made < ahs_par_threads() - 1 && ahs_fork_made < 63) {
        int k, started = 0;
        if (ahs_fork_made == 0) {
            /* What is read once and kept, read now, before threads read it. */
            (void)ahs_par_eager();
            /* The one-character texts are made on first use: all of them now. */
            for (k = 0; k < 128; k++) {
                char c = (char)k;
                (void)ahs_str_char(&c, 1);
            }
        }
#ifdef _WIN32
        {
            void *h = CreateThread(NULL, AHS_STACK_BYTES, ahs_fork_thread, NULL, 0x00010000UL, NULL);
            if (h) {
                CloseHandle(h);
                started = 1;
            }
        }
#else
        {
            pthread_t th;
            pthread_attr_t attr;
            if (pthread_attr_init(&attr) == 0) {
                if (pthread_attr_setstacksize(&attr, AHS_STACK_BYTES) == 0 &&
                    pthread_attr_setdetachstate(&attr, PTHREAD_CREATE_DETACHED) == 0 &&
                    pthread_create(&th, &attr, ahs_fork_thread, NULL) == 0)
                    started = 1;
                pthread_attr_destroy(&attr);
            }
        }
#endif
        if (started) {
            ahs_fork_made++;
            ahs_fork_idle++;
        }
    }
    if (ahs_fork_idle > 0) {
        ahs_fork_idle--;
        if (ahs_fork_active++ == 0) {
            first = 1;
#if defined(AHS_TLS_SLOW)
            mine = ahs_hot_main;
            ahs_hot_mine = &mine;
#endif
            ahs_par_on = 1;
        }
        ahs_fork_q[ahs_fork_qn++] = &task;
        queued = 1;
        AHS_FORK_WAKE(ahs_fork_cv);
    }
    AHS_FORK_UNLOCK();
    if (!queued) {
        if (!ahs_fork_side(fn, ctx, 0, &out[0])) return 0;
        if (!ahs_fork_side(fn, ctx, 1, &out[1])) {
            ahs_release(out[0]);
            return 0;
        }
        return 1;
    }
    ahs_in_worker = 1;
    ahs_fork_mine = 1;
    here = ahs_fork_side(fn, ctx, 1, &out[1]);
    {
        int spin;
        for (spin = 0; spin < 20000 && !__atomic_load_n(&task.done, __ATOMIC_ACQUIRE); spin++)
            ahs_pool_pause();
    }
    /* While the first call is not back, this thread takes calls handed over meanwhile: it
       counts as idle, so the thread making the first call may hand one to it. */
    AHS_FORK_LOCK();
    ahs_fork_idle++;
    while (!__atomic_load_n(&task.done, __ATOMIC_ACQUIRE)) {
        if (ahs_fork_qn > 0) {
            AhsForkTask *other = ahs_fork_q[--ahs_fork_qn];
            AHS_FORK_UNLOCK();
            ahs_call_depth = other->depth;
            other->ok = ahs_fork_side(other->fn, other->ctx, 0, &other->out);
            ahs_call_depth = depth;
            AHS_FORK_LOCK();
            __atomic_store_n(&other->done, 1, __ATOMIC_RELEASE);
            ahs_fork_idle++;
            AHS_FORK_WAKE(ahs_fork_cv);
            continue;
        }
        AHS_FORK_WAIT(ahs_fork_cv);
    }
    ahs_fork_idle--;
    if (--ahs_fork_active == 0) {
        ahs_par_on = 0;
#if defined(AHS_TLS_SLOW)
        /* The thread that started calls side by side ends them last: its values again. */
        if (first) {
            ahs_hot_main.roots = mine.roots;
            ahs_hot_main.roots_cap = mine.roots_cap;
        }
#endif
    }
    AHS_FORK_UNLOCK();
    (void)first;
    ahs_in_worker = saved_worker;
    ahs_fork_mine = saved_mine;
    ahs_try_top = saved_try;
    ahs_roots_len = saved_roots;
    ahs_call_depth = depth;
    if (!ahs_par_eager() && ahs_fork_now() - began < AHS_FORK_SHORT_NS)
        __atomic_store_n(&small[depth], 1, __ATOMIC_RELAXED);
    if (here && task.ok) {
        out[0] = task.out;
        return 1;
    }
    if (here) ahs_release(out[1]);
    if (task.ok) ahs_release(task.out);
    return 0;
#else
    (void)fn;
    (void)ctx;
    (void)out;
    (void)small;
    return 0;
#endif
}

/* Whether threads may read `v`: a number, a boolean, or a text, whose counts are taken now. */
AHS_FN int ahs_par_ready(AV v) {
    if (v.tag < AT_STR) return 1;
    if (v.tag != AT_STR) return 0;
    (void)ahs_str_offset(v.u.s, 1);
    return 1;
}

/* Whether threads may read every element of the list `l`. */
/* The elements `ahs_par_window` worked out a part of a list loop from, `n` from `from`. */
AHS_FN AV ahs_par_snap(AV l, size_t from, size_t n) {
    AV out = ahs_list_new(n);
    size_t k;
    for (k = 0; k < n && from + k < l.u.l->len; k++) ahs_list_push_move(out, ahs_retain(l.u.l->items[from + k]));
    return out;
}
/* The second of each pair in a loop's list, for `for k, v in pairs:` (DESIGN_V128); empty
   when any element is not a pair, so nothing is worked out ahead. */
AHS_FN AV ahs_par_seconds(AV l) {
    AV out;
    size_t k;
    for (k = 0; k < l.u.l->len; k++) {
        AV p = l.u.l->items[k];
        if (p.tag != AT_LIST || p.u.l->len != 2) return ahs_list_new(0);
    }
    out = ahs_list_new(l.u.l->len);
    for (k = 0; k < l.u.l->len; k++) ahs_list_push_move(out, ahs_retain(l.u.l->items[k].u.l->items[1]));
    return out;
}
/* Whole pairs (DESIGN_V133): every element a pair of plain values a thread may read. */
AHS_FN int ahs_par_ready_pairs(AV l) {
    size_t k;
    if (ahs_par_threads() < 2) return 0;
    for (k = 0; k < l.u.l->len; k++) {
        AV p = l.u.l->items[k];
        if (p.tag != AT_LIST || p.u.l->len != 2) return 0;
        if (!ahs_par_ready(p.u.l->items[0]) || !ahs_par_ready(p.u.l->items[1])) return 0;
    }
    return 1;
}
/* The pairs a part was worked out from, copied: a pair the body changes in place later still
   shows what was read. */
AHS_FN AV ahs_par_snap_pairs(AV l, size_t from, size_t n) {
    AV out = ahs_list_new(n);
    size_t k;
    for (k = 0; k < n && from + k < l.u.l->len; k++) {
        AV p = l.u.l->items[from + k], c;
        if (p.tag != AT_LIST || p.u.l->len != 2) break;
        c = ahs_list_new(2);
        ahs_list_push_move(c, ahs_retain(p.u.l->items[0]));
        ahs_list_push_move(c, ahs_retain(p.u.l->items[1]));
        ahs_list_push_move(out, c);
    }
    return out;
}
/* Whether the loop's element is still the plain value a part was worked out from. */
static inline __attribute__((unused)) int ahs_par_same(AV a, AV b) {
    if (a.tag != b.tag) return 0;
    switch (a.tag) {
    case AT_UNIT: return 1;
    case AT_INT: return a.u.i == b.u.i;
    case AT_FLOAT: return memcmp(&a.u.f, &b.u.f, sizeof(double)) == 0;
    case AT_BOOL: return a.u.b == b.u.b;
    case AT_STR: return a.u.s == b.u.s;
    default: return 0;
    }
}
/* The same where records may be elements and nothing changes one in place: a record is the
   same element while it is the same record (DESIGN_V157). */
static inline __attribute__((unused)) int ahs_par_same_deep(AV a, AV b) {
    if (a.tag == AT_MODEL && b.tag == AT_MODEL) return a.u.d == b.u.d;
    if (a.tag == AT_LIST && b.tag == AT_LIST) return a.u.l == b.u.l;
    return ahs_par_same(a, b);
}
/* The same for a pair, part by part (strings by content: the copy is not the object). */
static inline __attribute__((unused)) int ahs_par_same_pair(AV a, AV b) {
    size_t k;
    if (a.tag != AT_LIST || b.tag != AT_LIST || a.u.l->len != 2 || b.u.l->len != 2) return 0;
    for (k = 0; k < 2; k++) {
        AV x = a.u.l->items[k], y = b.u.l->items[k];
        if (x.tag == AT_STR && y.tag == AT_STR) {
            if (x.u.s != y.u.s && (x.u.s->len != y.u.s->len || memcmp(x.u.s->data, y.u.s->data, x.u.s->len) != 0)) return 0;
        } else if (!ahs_par_same(x, y)) {
            return 0;
        }
    }
    return 1;
}
/* Whether threads may read `v` and all it holds: plain values, and records whose fields are
   plain values or such records, `depth` levels down. Only where nothing changes a record in
   place between the work ahead and its use (DESIGN_V157). */
AHS_FN int ahs_par_ready_deep(AV v, int depth) {
    size_t k;
    if (ahs_par_ready(v)) return 1;
    if (depth <= 0) return 0;
    /* Lists too (DESIGN_V163): reading one writes nothing. */
    if (v.tag == AT_LIST) {
        for (k = 0; k < v.u.l->len; k++)
            if (!ahs_par_ready_deep(v.u.l->items[k], depth - 1)) return 0;
        return 1;
    }
    if (v.tag != AT_MODEL) return 0;
    for (k = 0; k < v.u.d->n; k++)
        if (!ahs_par_ready_deep(v.u.d->vals[k], depth - 1)) return 0;
    return 1;
}

/* Whether threads may read all of `v`, however deep (docs/DESIGN_V191.md): numbers,
   booleans, texts (counted now), and lists and records of them to any depth, at most a few
   million values; a map is never read by threads. For two calls side by side, which read a
   whole tree. */
AHS_FN int ahs_par_ready_all(AV v) {
    AV *stack;
    size_t n = 0, cap = 64, seen = 0;
    int ok = 1;
    if (ahs_par_ready(v)) return 1;
    if (v.tag != AT_LIST && v.tag != AT_MODEL) return 0;
    stack = (AV *)malloc(cap * sizeof(AV));
    if (!stack) return 0;
    stack[n++] = v;
    while (n > 0 && ok) {
        AV x = stack[--n];
        size_t k, len;
        AV *kids;
        if (++seen > ((size_t)1 << 22)) {
            ok = 0;
            break;
        }
        if (x.tag == AT_LIST) {
            len = x.u.l->len;
            kids = x.u.l->items;
        } else {
            len = x.u.d->n;
            kids = x.u.d->vals;
        }
        for (k = 0; k < len; k++) {
            AV c = kids[k];
            if (ahs_par_ready(c)) continue;
            if (c.tag != AT_LIST && c.tag != AT_MODEL) {
                ok = 0;
                break;
            }
            if (n == cap) {
                AV *more = (AV *)realloc(stack, cap * 2 * sizeof(AV));
                if (!more) {
                    ok = 0;
                    break;
                }
                stack = more;
                cap *= 2;
            }
            stack[n++] = c;
        }
    }
    free(stack);
    return ok;
}

AHS_FN int ahs_par_ready_items_deep(AV l) {
    size_t k;
    if (ahs_par_threads() < 2) return 0;
    for (k = 0; k < l.u.l->len; k++)
        if (!ahs_par_ready_deep(l.u.l->items[k], 3)) return 0;
    return 1;
}

/* How far a loop over the places of a list may work ahead from `from`: to the list's end and
   to the first element a thread may not read, both as they are at this refill, since the
   body may change the list (DESIGN_V156). */
AHS_FN size_t ahs_par_upto(size_t n, AV l, size_t from) {
    size_t k;
    if (l.tag != AT_LIST) return 0;
    if (n > l.u.l->len) n = l.u.l->len;
    for (k = from; k < n; k++)
        if (!ahs_par_ready(l.u.l->items[k])) return k;
    return n;
}

AHS_FN int ahs_par_ready_items(AV l) {
    size_t k;
    if (ahs_par_threads() < 2) return 0;
    for (k = 0; k < l.u.l->len; k++)
        if (!ahs_par_ready(l.u.l->items[k])) return 0;
    return 1;
}

AHS_FN AV ahs_par_list(size_t n, AhsParFn fn, void *ctx) {
    /* The results and which elements are kept live in values registered on the root stack,
       so an error a `try` takes releases them with everything else. */
    AV store, keepv, res;
    AV *out;
    unsigned char *keep;
    size_t i = 0, k;
    int threads = ahs_par_inside || ahs_in_worker ? 1 : ahs_par_threads();
    clock_t t0 = clock();
    if (n > AHS_MAX_LOOP_ITERATIONS) ahs_loop_limit();
    store = ahs_list_new(n);
    for (k = 0; k < n; k++) store.u.l->items[k] = ahs_unit();
    store.u.l->len = n;
    ahs_root(&store);
    keepv = ahs_str_new(NULL, 0);
    ahs_root(&keepv);
    keepv.u.s->len = 0;
    if (n) {
        AStr *ks = (AStr *)ahs_alloc(sizeof(AStr) + n + 1);
        memset(ks, 0, sizeof(AStr) + n + 1);
        ks->rc = 1;
        ks->len = n;
        ks->cap = n;
        ahs_release(keepv);
        keepv.tag = AT_STR;
        keepv.u.s = ks;
    }
    out = store.u.l->items;
    keep = (unsigned char *)keepv.u.s->data;
    /* The first elements here, until the clock says whether threads would pay. The clock is
       read at the 1st, 2nd, 4th, 8th.. element: rarely, as reading it costs. */
    while (i < n) {
        if (threads > 1 && (ahs_par_eager() || (i >= 1 && (i & (i - 1)) == 0))) {
            clock_t spent = clock() - t0;
            int go = ahs_par_eager();
            if (!go && t0 != (clock_t)-1 && spent > 0 &&
                (double)spent * 1e6 / CLOCKS_PER_SEC >= 50.0) {
                double rest = (double)spent / (double)i * (double)(n - i) / CLOCKS_PER_SEC;
                if (rest >= 0.0002)
                    go = 1;
                else if (rest < 0.0005)
                    threads = 1;
            }
            if (go) {
                AhsParJob j;
                j.fn = fn;
                j.ctx = ctx;
                j.n = n;
                j.from = i;
                j.block = (n - i) / ((size_t)threads * 16);
                if (j.block < 1) j.block = 1;
                j.off = 0;
                j.out = out;
                j.keep = keep;
                j.next = 0;
                j.fail = n;
                j.depth = ahs_call_depth;
                ahs_par_inside = 1;
                if (ahs_par_spread(&j, threads)) {
                    ahs_par_inside = 0;
                    if (j.fail < n) {
                        /* Kept up to the element that failed; the rest goes on here. */
                        for (k = j.fail; k < n; k++) {
                            if (keep[k]) ahs_release(out[k]);
                            out[k] = ahs_unit();
                            keep[k] = 0;
                        }
                        i = j.fail;
                        threads = 1;
                        continue;
                    }
                    i = n;
                    break;
                }
                ahs_par_inside = 0;
                threads = 1;
            }
        }
        keep[i] = (unsigned char)fn(ctx, i, &out[i]);
        i++;
    }
    res = ahs_list_new(n);
    for (k = 0; k < n; k++) {
        if (keep[k])
            ahs_list_push_move(res, out[k]);
        out[k] = ahs_unit();
    }
    ahs_unroot(&keepv);
    ahs_unroot(&store);
    return res;
}

/* The calls a loop makes for its passes `from` .. on (docs/DESIGN_V79.md): worked out on every
 * core, up to the first that fails, as a list. The part grows with `from`, from 32 passes a
 * thread to 32,768, so a loop that ends early has made at most about twice the calls it
 * needed. `*use` becomes 0 when threads cannot pay or are not to be had, and the loop then
 * makes its calls itself. Nothing an element does here is reported: a pass whose call
 * failed makes the call again in the loop's body, where the error is the program's. */
AHS_FN AV ahs_par_window(size_t n, size_t from, AhsParFn fn, void *ctx, int *use) {
    AV res = ahs_list_new(0);
    AV store, keepv;
    AhsParJob j;
    size_t w, i, k, got;
    int threads, go, was_worker;
    clock_t t0;
    if (!*use || from >= n) return res;
    threads = ahs_par_inside || ahs_in_worker ? 1 : ahs_par_threads();
    if (threads < 2) {
        *use = 0;
        return res;
    }
    w = from > (size_t)threads * 32 ? from : (size_t)threads * 32;
    if (w > ((size_t)1 << 15)) w = (size_t)1 << 15;
    if (w > n - from) w = n - from;
    store = ahs_list_new(w);
    for (k = 0; k < w; k++) store.u.l->items[k] = ahs_unit();
    store.u.l->len = w;
    ahs_root(&store);
    keepv = ahs_str_new(NULL, 0);
    ahs_root(&keepv);
    {
        AStr *ks = (AStr *)ahs_alloc(sizeof(AStr) + w + 1);
        memset(ks, 0, sizeof(AStr) + w + 1);
        ks->rc = 1;
        ks->len = w;
        ks->cap = w;
        ahs_release(keepv);
        keepv.tag = AT_STR;
        keepv.u.s = ks;
    }
    j.fn = fn;
    j.ctx = ctx;
    j.n = from + w;
    j.from = from;
    j.off = from;
    j.out = store.u.l->items;
    j.keep = (unsigned char *)keepv.u.s->data;
    j.next = 0;
    j.fail = from + w;
    j.depth = ahs_call_depth;
    j.block = 1;
    ahs_par_inside = 1;
    was_worker = ahs_in_worker;
    ahs_in_worker = 1;
    go = ahs_par_eager();
    t0 = clock();
    /* The first passes here, one at a time, until the clock says whether threads would pay. */
    for (i = 0; i < w; i++) {
        if (!go && i >= 1 && (i & (i - 1)) == 0 && t0 != (clock_t)-1) {
            clock_t spent = clock() - t0;
            if (spent > 0 && (double)spent * 1e6 / CLOCKS_PER_SEC >= 50.0) {
                double rest = (double)spent / (double)i * (double)(w - i) / CLOCKS_PER_SEC;
                if (rest >= 0.0002) go = 1;
            }
        }
        if (go) {
            j.from = from + i;
            j.block = (w - i) / ((size_t)threads * 16);
            if (j.block < 1) j.block = 1;
            if (!ahs_par_spread(&j, threads)) {
                ahs_in_worker = 1;
                ahs_par_block(&j, from + i, from + w);
            }
            break;
        }
        ahs_par_block(&j, from + i, from + i + 1);
        if (j.fail < from + w) break;
    }
    ahs_in_worker = was_worker;
    ahs_par_inside = 0;
    got = j.fail - from;
    for (k = 0; k < w; k++) {
        if (k < got)
            ahs_list_push_move(res, store.u.l->items[k]);
        else if (j.keep[k])
            ahs_release(store.u.l->items[k]);
        store.u.l->items[k] = ahs_unit();
    }
    ahs_unroot(&keepv);
    ahs_unroot(&store);
    return res;
}
