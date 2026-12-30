#include <openssl/aead.h>
#include <openssl/bn.h>
#include <openssl/ec.h>
#include <openssl/ecdsa.h>
#include <openssl/err.h>
#include <openssl/hmac.h>
#include <openssl/mem.h>
#include <openssl/nid.h>
#include <openssl/sha.h>
#include <stdbool.h>
#include <stdint.h>

#ifndef OPENSSL_IS_AWSLC
#error "Use the pinned AWS-LC headers."
#endif

enum {
    GCM_KEY_BYTES = 32,
    GCM_NONCE_BYTES = 12,
    GCM_TAG_BYTES = 16,
    SCALAR_BYTES = 32,
    SIGNATURE_BYTES = 2 * SCALAR_BYTES,
    POINT_BYTES = 1 + SIGNATURE_BYTES,
    BACKEND_ERROR = -1
};

// SP 800-38D section 5.2.1.1 limits plaintext and associated data in bits.
static const uint64_t GCM_MAX_PLAIN = (UINT64_C(1) << 36) - 32;
static const uint64_t GCM_MAX_AAD = UINT64_MAX / 8;

static int aes_gcm(bool seal, const uint8_t *key, size_t key_len, const uint8_t *nonce,
                   size_t nonce_len, const uint8_t *aad, size_t aad_len, const uint8_t *in,
                   size_t size, uint8_t *out, size_t capacity) {
    if (!key || key_len != GCM_KEY_BYTES || !nonce || nonce_len != GCM_NONCE_BYTES ||
        (!aad && aad_len) || aad_len > GCM_MAX_AAD || (!in && size) || (!out && capacity)) return 0;
    size_t plain_len = seal ? size : capacity;
    size_t cipher_len = seal ? capacity : size;
    if (plain_len > GCM_MAX_PLAIN || cipher_len < GCM_TAG_BYTES ||
        cipher_len - GCM_TAG_BYTES != plain_len) return 0;

    // A zero-length Blood slice can have a null address. A tag alone still needs authentication.
    uint8_t empty = 0;
    if (!out) out = &empty;
    if (!in) in = &empty;
    if (!aad) aad = &empty;
    EVP_AEAD_CTX ctx;
    EVP_AEAD_CTX_zero(&ctx);
    size_t written = 0;
    int ok = EVP_AEAD_CTX_init(&ctx, EVP_aead_aes_256_gcm(), key, key_len, GCM_TAG_BYTES, NULL);
    if (ok) {
        ok = seal ? EVP_AEAD_CTX_seal(&ctx, out, &written, capacity, nonce, nonce_len, in, size, aad, aad_len)
                  : EVP_AEAD_CTX_open(&ctx, out, &written, capacity, nonce, nonce_len, in, size, aad, aad_len);
    }
    EVP_AEAD_CTX_cleanup(&ctx);
    OPENSSL_cleanse(&ctx, sizeof(ctx));
    if (!ok || written != capacity) {
        OPENSSL_cleanse(out, capacity);
        ERR_clear_error();
        return 0;
    }
    return 1;
}

int rk_aes_256_gcm_seal(const uint8_t *key, size_t key_len, const uint8_t *nonce, size_t nonce_len,
                        const uint8_t *aad, size_t aad_len, const uint8_t *in, size_t size,
                        uint8_t *out, size_t capacity) {
    return aes_gcm(true, key, key_len, nonce, nonce_len, aad, aad_len, in, size, out, capacity);
}

int rk_aes_256_gcm_open(const uint8_t *key, size_t key_len, const uint8_t *nonce, size_t nonce_len,
                        const uint8_t *aad, size_t aad_len, const uint8_t *in, size_t size,
                        uint8_t *out, size_t capacity) {
    return aes_gcm(false, key, key_len, nonce, nonce_len, aad, aad_len, in, size, out, capacity);
}

int rk_sha256(const uint8_t *data, size_t size, uint8_t *out, size_t capacity) {
    if ((!data && size) || !out || capacity != SHA256_DIGEST_LENGTH) return 0;
    return SHA256(data, size, out) == out;
}

int rk_hmac_sha256(const uint8_t *key, size_t width, const uint8_t *data,
                   size_t size, uint8_t *out, size_t capacity) {
    if ((!key && width) || (!data && size) || !out || capacity != SHA256_DIGEST_LENGTH) return 0;
    // HMAC distinguishes an empty key from a request to reuse a key.
    static const uint8_t empty = 0;
    unsigned int written = 0;
    int ok = HMAC(EVP_sha256(), width ? key : &empty, width, data, size, out, &written) == out
             && written == SHA256_DIGEST_LENGTH;
    if (!ok) {
        OPENSSL_cleanse(out, capacity);
        ERR_clear_error();
    }
    return ok;
}

int rk_ct_equal(const uint8_t *a, size_t size, const uint8_t *b, size_t other) {
    // Slice lengths are public. Only AWS-LC compares the contents.
    if (size != other) return 0;
    return size == 0 || (a && b && CRYPTO_memcmp(a, b, size) == 0);
}

// Set the private key before multiplication. AWS-LC checks for zero and
// values outside the group order without reducing an invalid scalar.
static int load_scalar(const uint8_t *bytes, size_t size, EC_KEY **out) {
    if (!bytes || size != SCALAR_BYTES) return 0;
    ERR_clear_error();
    EC_KEY *key = EC_KEY_new_by_curve_name(NID_X9_62_prime256v1);
    BIGNUM *secret = BN_bin2bn(bytes, size, NULL);
    int ok = key && secret && EC_KEY_set_private_key(key, secret);
    BN_clear_free(secret);
    if (!ok) {
        uint32_t error = ERR_peek_last_error();
        EC_KEY_free(key);
        ERR_clear_error();
        if (ERR_GET_LIB(error) == ERR_LIB_EC && ERR_GET_REASON(error) == EC_R_INVALID_PRIVATE_KEY) {
            return 0;
        }
        return BACKEND_ERROR;
    }
    *out = key;
    return 1;
}

int rk_p256_scalar(const uint8_t *bytes, size_t size) {
    EC_KEY *key = NULL;
    int status = load_scalar(bytes, size, &key);
    EC_KEY_free(key);
    return status;
}

int rk_p256_derive(const uint8_t *bytes, size_t size, uint8_t *out, size_t capacity) {
    if (!out || capacity != POINT_BYTES) return 0;
    EC_KEY *key = NULL;
    if (load_scalar(bytes, size, &key) != 1) return 0;
    const EC_GROUP *group = EC_KEY_get0_group(key);
    EC_POINT *point = EC_POINT_new(group);
    int ok = point && EC_POINT_mul(group, point, EC_KEY_get0_private_key(key), NULL, NULL, NULL)
             && EC_POINT_point2oct(group, point, POINT_CONVERSION_UNCOMPRESSED,
                                   out, capacity, NULL) == POINT_BYTES;
    EC_POINT_free(point);
    EC_KEY_free(key);
    if (!ok) ERR_clear_error();
    return ok;
}

static EC_KEY *load_point(const uint8_t *bytes, size_t size) {
    if (!bytes || size != POINT_BYTES || bytes[0] != POINT_CONVERSION_UNCOMPRESSED) return NULL;
    const EC_GROUP *group = EC_group_p256();
    EC_POINT *point = EC_POINT_new(group);
    EC_KEY *key = EC_KEY_new_by_curve_name(NID_X9_62_prime256v1);
    int ok = key && point && EC_POINT_oct2point(group, point, bytes, size, NULL)
             && EC_KEY_set_public_key(key, point) && EC_KEY_check_key(key);
    EC_POINT_free(point);
    if (!ok) {
        EC_KEY_free(key);
        ERR_clear_error();
        return NULL;
    }
    return key;
}

int rk_p256_point(const uint8_t *bytes, size_t size) {
    EC_KEY *key = load_point(bytes, size);
    if (!key) return 0;
    EC_KEY_free(key);
    return 1;
}

// JOSE encodes two padded unsigned integers, without a DER envelope.
int rk_es256_sign(const uint8_t *bytes, size_t size, const uint8_t *digest,
                  size_t width, uint8_t *out, size_t capacity) {
    if (!digest || width != SHA256_DIGEST_LENGTH || !out || capacity != SIGNATURE_BYTES) return 0;
    EC_KEY *key = NULL;
    if (load_scalar(bytes, size, &key) != 1) return 0;
    ECDSA_SIG *sig = ECDSA_do_sign(digest, width, key);
    EC_KEY_free(key);
    int ok = sig && BN_bn2bin_padded(out, SCALAR_BYTES, ECDSA_SIG_get0_r(sig))
             && BN_bn2bin_padded(out + SCALAR_BYTES, SCALAR_BYTES, ECDSA_SIG_get0_s(sig));
    ECDSA_SIG_free(sig);
    if (!ok) {
        OPENSSL_cleanse(out, capacity);
        ERR_clear_error();
    }
    return ok;
}

int rk_es256_verify(const uint8_t *point, size_t size, const uint8_t *digest,
                    size_t width, const uint8_t *raw, size_t length) {
    if (!digest || width != SHA256_DIGEST_LENGTH || !raw || length != SIGNATURE_BYTES) return 0;
    EC_KEY *key = load_point(point, size);
    if (!key) return 0;
    ECDSA_SIG *sig = ECDSA_SIG_new();
    BIGNUM *r = BN_bin2bn(raw, SCALAR_BYTES, NULL);
    BIGNUM *s = BN_bin2bn(raw + SCALAR_BYTES, SCALAR_BYTES, NULL);
    int ok = 0;
    if (sig && r && s && ECDSA_SIG_set0(sig, r, s)) {
        ok = ECDSA_do_verify(digest, width, sig, key) == 1;
    } else {
        BN_free(r);
        BN_free(s);
    }
    ECDSA_SIG_free(sig);
    EC_KEY_free(key);
    if (!ok) ERR_clear_error();
    return ok;
}
