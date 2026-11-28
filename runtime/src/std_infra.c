/* std_infra.c - C helpers of the tier-3b infrastructure clients (docs/STDLIB.md
 * "Уровень 3б"; runtime/ABI.md section 24): cloud.s3 and cloud.blob are
 * Zell (compiler/src/sema/stdlib_src/{s3*,blob}.zl). Here: their immortal
 * sentinel errors and an amortized in-place byte append (Go's
 * append(a, b...)). The Kafka and Redis clients moved to
 * github.com/zell-lang/kafka and /redis with their helpers in Zell. */
#include "rt_internal.h"

#define INFRA_SENTINEL(fn, lit)                                                       \
    static ZELL_STRING_STORAGE(sizeof(lit)) fn##_msg = ZELL_STRING_INIT(fn##_msg, lit); \
    static zell_error fn##_err = { .hdr = { ZELL_RC_IMMORTAL, &zell_type_error },     \
                                    .message = (zell_string *)&fn##_msg };              \
    zell_error *fn(void) { return &fn##_err; }

/* cloud.s3 */
INFRA_SENTINEL(zell_cloud_s3_err_no_such_key, "s3: NoSuchKey")
INFRA_SENTINEL(zell_cloud_s3_err_no_such_bucket, "s3: NoSuchBucket")
INFRA_SENTINEL(zell_cloud_s3_err_access_denied, "s3: AccessDenied")
INFRA_SENTINEL(zell_cloud_s3_err_precondition, "s3: PreconditionFailed")
/* cloud.blob */
INFRA_SENTINEL(zell_cloud_blob_err_not_found, "blob: not found")

/* append(a, b...) with Go's growth: out shares a's backing when it has room. */
void zell_data_rt_append(const zell_slice *a, const zell_slice *b, zell_slice *out) {
    *out = *a;
    zell_retain(out->backing);
    if (b && b->len > 0) zell_slice_append_slice(out, 1, NULL, b);
}
