/* std_infra.c - C helpers of the tier-3b infrastructure clients (docs/STDLIB.md
 * "Уровень 3б"; runtime/ABI.md section 24): data.redis, cloud.s3 and
 * cloud.blob are Zell (compiler/src/sema/stdlib_src/{redis*,s3*,blob}.zl).
 * Here: their immortal sentinel errors, an amortized in-place byte append
 * (Go's append(a, b...)) and CRC16/XMODEM (Redis Cluster key slots). The
 * Kafka client moved to github.com/zell-lang/kafka with its CRC-32C and
 * murmur2 in Zell. */
#include "rt_internal.h"

#define INFRA_SENTINEL(fn, lit)                                                       \
    static ZELL_STRING_STORAGE(sizeof(lit)) fn##_msg = ZELL_STRING_INIT(fn##_msg, lit); \
    static zell_error fn##_err = { .hdr = { ZELL_RC_IMMORTAL, &zell_type_error },     \
                                    .message = (zell_string *)&fn##_msg };              \
    zell_error *fn(void) { return &fn##_err; }

/* data.redis */
INFRA_SENTINEL(zell_data_redis_err_nil, "redis: nil")
INFRA_SENTINEL(zell_data_redis_err_closed, "redis: client is closed")
INFRA_SENTINEL(zell_data_redis_err_tx_failed, "redis: transaction failed (a watched key changed)")
INFRA_SENTINEL(zell_data_redis_err_pool_timeout, "redis: connection pool timeout")
INFRA_SENTINEL(zell_data_redis_err_cross_slot, "redis: keys of the command map to different cluster slots")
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

/* append(a, s...) for a string. */
void zell_data_rt_append_str(const zell_slice *a, const zell_string *s, zell_slice *out) {
    *out = *a;
    zell_retain(out->backing);
    int64_t n = s ? s->len : 0;
    if (n == 0) return;
    zell_slice tmp = { (void *)s->data, n, n, NULL };
    zell_slice_append_slice(out, 1, NULL, &tmp);
}

/* CRC16/XMODEM (polynomial 0x1021, init 0) of a string: Redis Cluster's
 * HASH_SLOT = crc16(key) mod 16384. */
int64_t zell_data_rt_crc16(const zell_string *s) {
    uint16_t crc = 0;
    int64_t n = s ? s->len : 0;
    for (int64_t i = 0; i < n; i++) {
        crc ^= (uint16_t)((uint8_t)s->data[i] << 8);
        for (int k = 0; k < 8; k++) crc = (crc & 0x8000) ? (uint16_t)((crc << 1) ^ 0x1021) : (uint16_t)(crc << 1);
    }
    return crc;
}
