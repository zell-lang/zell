/* Tests of std_infra.c (runtime/ABI.md section 24): the in-place byte
 * append and the sentinels. */
#include "test.h"

void zell_data_rt_append(const zell_slice *a, const zell_slice *b, zell_slice *out);
zell_error *zell_cloud_s3_err_no_such_key(void);

static zell_slice bytes_of(const char *s) {
    zell_slice b;
    zell_string *t = S(s);
    zell_string_to_bytes(&b, t);
    zell_release(t);
    return b;
}

TEST(test_append) {
    zell_slice a = { 0 }, out;
    zell_slice x = bytes_of("hello ");
    zell_data_rt_append(&a, &x, &out);
    assert(out.len == 6);
    zell_slice w = bytes_of("world");
    zell_slice out2;
    zell_data_rt_append(&out, &w, &out2);
    assert(out2.len == 11 && memcmp(out2.data, "hello world", 11) == 0);
    /* amortized growth: appending many small pieces reuses the backing */
    zell_slice acc = out2, next;
    zell_retain(acc.backing);
    for (int i = 0; i < 1000; i++) {
        zell_data_rt_append(&acc, &w, &next);
        zell_slice_release(&acc);
        acc = next;
    }
    assert(acc.len == 11 + 5000 && acc.cap >= acc.len);
    zell_slice_release(&acc);
    zell_slice_release(&w);
    zell_slice_release(&out2);
    zell_slice_release(&out);
    zell_slice_release(&x);
}

TEST(test_sentinels) {
    assert(STR_IS(zell_cloud_s3_err_no_such_key()->message, "s3: NoSuchKey"));
    assert(zell_cloud_s3_err_no_such_key() == zell_cloud_s3_err_no_such_key());
}

int main(void) {
    printf("std_infra\n");
    RUN(test_append);
    RUN(test_sentinels);
    return 0;
}
