#include <limits.h>
#include <stdint.h>
#include <string.h>
#include <openssl/bytestring.h>
#include <openssl/err.h>
#include <openssl/evp.h>
#include <openssl/mem.h>
#include <openssl/obj.h>
#include <openssl/ocsp.h>
#include <openssl/pem.h>
#include <openssl/ssl.h>
#include <openssl/x509.h>

#ifndef OPENSSL_IS_AWSLC
#error "Use the pinned AWS-LC headers."
#endif

// Keep the status values in sync with the private Blood service.
enum {
    RK_OK = 1, RK_READ = -1, RK_WRITE = -2, RK_FAILED = -3, RK_NAME = -4,
    RK_UNTRUSTED = -5, RK_EXPIRED = -6, RK_REVOKED = -7, RK_STAPLE = -8,
    RK_CRL = -9, RK_ALPN = -10, RK_VERSION = -11,
    ROOT_DER = 1, ROOT_CA = 2, ROOT_PEM = 3, DENIED = 4, CRL_DER = 5,
    MAX_DNS = 253, MAX_LABEL = 63, MAX_RECORD = 16384, STATUS_REQUEST = 5,
    OCSP_CLOCK_SKEW = 300, OCSP_USE_NEXT_UPDATE = -1
};

static const uint8_t protocols[] = {8, 'h', 't', 't', 'p', '/', '1', '.', '1'};

typedef struct {
    SSL *ssl;
    STACK_OF(X509) *denied;
    int fault;
    int started;
    int ready;
} Session;

static Session *session(uint64_t handle) {
    return (Session *)(uintptr_t)handle;
}

static int certificate_fault(int code) {
    switch (code) {
        case X509_V_ERR_HOSTNAME_MISMATCH:
        case X509_V_ERR_IP_ADDRESS_MISMATCH: return RK_NAME;
        case X509_V_ERR_CERT_NOT_YET_VALID:
        case X509_V_ERR_CERT_HAS_EXPIRED: return RK_EXPIRED;
        case X509_V_ERR_CERT_REVOKED: return RK_REVOKED;
        case X509_V_ERR_CRL_HAS_EXPIRED:
        case X509_V_ERR_CRL_NOT_YET_VALID:
        case X509_V_ERR_CRL_SIGNATURE_FAILURE:
        case X509_V_ERR_UNABLE_TO_GET_CRL:
        case X509_V_ERR_UNABLE_TO_GET_CRL_ISSUER:
        case X509_V_ERR_KEYUSAGE_NO_CRL_SIGN:
        case X509_V_ERR_UNHANDLED_CRITICAL_CRL_EXTENSION: return RK_CRL;
        case X509_V_ERR_OUT_OF_MEM: return RK_FAILED;
        default: return RK_UNTRUSTED;
    }
}

// RFC 7633 makes a missing status response fatal for a leaf with status_request.
static int staple_required(X509 *leaf) {
    ASN1_OBJECT *oid = OBJ_txt2obj("1.3.6.1.5.5.7.1.24", 1);
    if (!oid) return -1;
    int at = X509_get_ext_by_OBJ(leaf, oid, -1);
    int duplicate = at >= 0 && X509_get_ext_by_OBJ(leaf, oid, at) >= 0;
    ASN1_OBJECT_free(oid);
    if (duplicate) return -1;
    if (at < 0) return 0;
    ASN1_OCTET_STRING *value = X509_EXTENSION_get_data(X509_get_ext(leaf, at));
    if (!value || ASN1_STRING_length(value) <= 0) return -1;
    CBS data, features;
    CBS_init(&data, ASN1_STRING_get0_data(value), (size_t)ASN1_STRING_length(value));
    if (!CBS_get_asn1(&data, &features, CBS_ASN1_SEQUENCE) || CBS_len(&data) || !CBS_len(&features)) return -1;
    int required = 0;
    while (CBS_len(&features)) {
        uint64_t feature;
        if (!CBS_get_asn1_uint64(&features, &feature) || feature > UINT16_MAX) return -1;
        if (feature == STATUS_REQUEST) required = 1;
    }
    return required;
}

static int status_for_leaf(OCSP_BASICRESP *basic, X509 *leaf, X509 *issuer) {
    // The CertID hash identifies the issuer. AWS-LC verifies the response signature separately.
    const EVP_MD *hashes[] = {EVP_sha256(), EVP_sha1()};
    int matches = 0, status = V_OCSP_CERTSTATUS_UNKNOWN;
    ASN1_GENERALIZEDTIME *issued = NULL, *expires = NULL;
    for (size_t i = 0; i < sizeof(hashes) / sizeof(hashes[0]); i++) {
        OCSP_CERTID *id = OCSP_cert_to_id(hashes[i], leaf, issuer);
        if (!id) return RK_FAILED;
        int at = OCSP_resp_find(basic, id, -1);
        if (at >= 0) {
            int ok = OCSP_resp_find(basic, id, at) < 0 &&
                     OCSP_resp_find_status(basic, id, &status, NULL, NULL, &issued, &expires) == 1;
            OCSP_CERTID_free(id);
            if (!ok || ++matches > 1) return RK_STAPLE;
        } else {
            OCSP_CERTID_free(id);
        }
    }
    if (!matches || !issued || !expires ||
        OCSP_check_validity(issued, expires, OCSP_CLOCK_SKEW, OCSP_USE_NEXT_UPDATE) != 1) return RK_STAPLE;
    if (status == V_OCSP_CERTSTATUS_REVOKED) return RK_REVOKED;
    return status == V_OCSP_CERTSTATUS_GOOD ? RK_OK : RK_STAPLE;
}

static int check_staple(SSL *ssl, STACK_OF(X509) *chain, X509_STORE *store) {
    X509 *leaf = sk_X509_value(chain, 0);
    int required = staple_required(leaf);
    const uint8_t *data = NULL;
    size_t len = 0;
    SSL_get0_ocsp_response(ssl, &data, &len);
    if (required < 0) return RK_STAPLE;
    if (!len) return required ? RK_STAPLE : RK_OK;
    if (!data || len > LONG_MAX || sk_X509_num(chain) < 2) return RK_STAPLE;
    const uint8_t *end = data + len;
    OCSP_RESPONSE *response = d2i_OCSP_RESPONSE(NULL, &data, (long)len);
    OCSP_BASICRESP *basic = NULL;
    if (response && data == end && OCSP_response_status(response) == OCSP_RESPONSE_STATUS_SUCCESSFUL) {
        basic = OCSP_response_get1_basic(response);
    }
    int result = RK_STAPLE;
    if (basic && OCSP_basic_verify(basic, chain, store, 0) == 1) {
        result = status_for_leaf(basic, leaf, sk_X509_value(chain, 1));
    }
    OCSP_BASICRESP_free(basic);
    OCSP_RESPONSE_free(response);
    return result;
}

static int verify_chain(X509_STORE_CTX *ctx, void *arg) {
    (void)arg;
    SSL *ssl = X509_STORE_CTX_get_ex_data(ctx, SSL_get_ex_data_X509_STORE_CTX_idx());
    Session *s = ssl ? SSL_get_app_data(ssl) : NULL;
    if (!s) return 0;
    if (X509_verify_cert(ctx) != 1) {
        s->fault = certificate_fault(X509_STORE_CTX_get_error(ctx));
        return 0;
    }
    STACK_OF(X509) *chain = X509_STORE_CTX_get0_chain(ctx);
    if (!chain || !sk_X509_num(chain)) return 0;
    // The OS can distrust any certificate on the verified path, including the trust anchor.
    for (size_t i = 0; i < sk_X509_num(chain); i++) {
        for (size_t j = 0; j < sk_X509_num(s->denied); j++) {
            if (X509_cmp(sk_X509_value(chain, i), sk_X509_value(s->denied, j)) == 0) {
                s->fault = RK_UNTRUSTED;
                X509_STORE_CTX_set_error(ctx, X509_V_ERR_CERT_REJECTED);
                return 0;
            }
        }
    }
    int status = check_staple(ssl, chain, X509_STORE_CTX_get0_store(ctx));
    if (status == RK_OK) return 1;
    s->fault = status;
    X509_STORE_CTX_set_error(ctx, X509_V_ERR_APPLICATION_VERIFICATION);
    return 0;
}

static int select_http(SSL *ssl, const uint8_t **out, uint8_t *len, const uint8_t *in,
                       unsigned offered, void *arg) {
    (void)arg;
    uint8_t *selected = NULL;
    if (SSL_select_next_proto(&selected, len, protocols, sizeof(protocols), in, offered)
        != OPENSSL_NPN_NEGOTIATED) {
        Session *s = SSL_get_app_data(ssl);
        if (s) s->fault = RK_ALPN;
        return SSL_TLSEXT_ERR_ALERT_FATAL;
    }
    *out = selected;
    return SSL_TLSEXT_ERR_OK;
}

static SSL_CTX *context(void) {
    ERR_clear_error();
    SSL_CTX *ctx = SSL_CTX_new(TLS_method());
    if (!ctx || !SSL_CTX_set_min_proto_version(ctx, TLS1_3_VERSION) ||
        !SSL_CTX_set_max_proto_version(ctx, TLS1_3_VERSION) || !SSL_CTX_set_num_tickets(ctx, 0)) {
        SSL_CTX_free(ctx);
        return NULL;
    }
    SSL_CTX_set_session_cache_mode(ctx, SSL_SESS_CACHE_OFF);
    return ctx;
}

static int set_chain(SSL_CTX *ctx, const uint8_t *chain, size_t len) {
    if (!chain || !len || len > LONG_MAX) return 0;
    const uint8_t *cursor = chain, *end = chain + len;
    while (cursor < end) {
        int first = cursor == chain;
        X509 *cert = d2i_X509(NULL, &cursor, (long)(end - cursor));
        if (!cert) return 0;
        int ok = first ? SSL_CTX_use_certificate(ctx, cert) : SSL_CTX_add1_chain_cert(ctx, cert);
        X509_free(cert);
        if (!ok) return 0;
    }
    return 1;
}

uint64_t rk_tls_identity(const uint8_t *chain, size_t len, const uint8_t *key, size_t size,
                         const uint8_t *staple, size_t bytes) {
    if (!key || !size || (!staple && bytes)) return 0;
    SSL_CTX *ctx = context();
    if (!ctx) return 0;
    CBS encoded;
    CBS_init(&encoded, key, size);
    EVP_PKEY *pkey = EVP_parse_private_key(&encoded);
    int ok = pkey && !CBS_len(&encoded) && set_chain(ctx, chain, len) &&
             SSL_CTX_use_PrivateKey(ctx, pkey) && SSL_CTX_check_private_key(ctx) &&
             (!bytes || SSL_CTX_set_ocsp_response(ctx, staple, bytes));
    EVP_PKEY_free(pkey);
    if (!ok) {
        SSL_CTX_free(ctx);
        ERR_clear_error();
        return 0;
    }
    SSL_CTX_set_alpn_select_cb(ctx, select_http, NULL);
    return (uint64_t)(uintptr_t)ctx;
}

void rk_tls_release(uint64_t identity) {
    SSL_CTX_free((SSL_CTX *)(uintptr_t)identity);
}

void rk_tls_free(uint64_t handle) {
    Session *s = session(handle);
    if (!s) return;
    SSL_free(s->ssl);
    sk_X509_pop_free(s->denied, X509_free);
    OPENSSL_free(s);
    ERR_clear_error();
}

static Session *create_session(SSL_CTX *ctx) {
    Session *s = OPENSSL_zalloc(sizeof(*s));
    if (!s) return NULL;
    s->ssl = SSL_new(ctx);
    BIO *incoming = BIO_new(BIO_s_mem()), *outgoing = BIO_new(BIO_s_mem());
    if (!s->ssl || !incoming || !outgoing || !SSL_set_app_data(s->ssl, s) ||
        !BIO_set_mem_eof_return(incoming, -1)) {
        BIO_free(incoming);
        BIO_free(outgoing);
        rk_tls_free((uint64_t)(uintptr_t)s);
        return NULL;
    }
    SSL_set_bio(s->ssl, incoming, outgoing);
    SSL_set_mode(s->ssl, SSL_MODE_ENABLE_PARTIAL_WRITE | SSL_MODE_ACCEPT_MOVING_WRITE_BUFFER);
    return s;
}

uint64_t rk_tls_accept(uint64_t identity) {
    if (!identity) return 0;
    ERR_clear_error();
    Session *s = create_session((SSL_CTX *)(uintptr_t)identity);
    if (s) SSL_set_accept_state(s->ssl);
    return (uint64_t)(uintptr_t)s;
}

static int valid_dns(const char *name, size_t size) {
    size_t label = 0;
    int numeric = 1;
    for (size_t i = 0; i < size; i++) {
        char ch = name[i];
        if (ch == '.') {
            if (!label || name[i - 1] == '-') return 0;
            label = 0;
            continue;
        }
        if (ch < '0' || ch > '9') {
            numeric = 0;
            if (!(ch >= 'A' && ch <= 'Z') && !(ch >= 'a' && ch <= 'z') &&
                !(ch == '-' && label)) return 0;
        }
        if (++label > MAX_LABEL) return 0;
    }
    return !numeric && label && name[size - 1] != '-';
}

static int configure_client(SSL *ssl, const char *name, size_t size, int ip) {
    SSL_set_connect_state(ssl);
    SSL_enable_ocsp_stapling(ssl);
    if (SSL_set_alpn_protos(ssl, protocols, sizeof(protocols)) != 0) return 0;
    X509_VERIFY_PARAM *params = SSL_get0_param(ssl);
    if (!params || !X509_VERIFY_PARAM_set_flags(params, X509_V_FLAG_PARTIAL_CHAIN)) return 0;
    if (ip) return X509_VERIFY_PARAM_set1_ip_asc(params, name);
    SSL_set_hostflags(ssl, X509_CHECK_FLAG_NEVER_CHECK_SUBJECT);
    return valid_dns(name, size) && SSL_set1_host(ssl, name) && SSL_set_tlsext_host_name(ssl, name);
}

uint64_t rk_tls_client(const uint8_t *host, size_t size, int ip) {
    if (!host || !size || size > MAX_DNS || memchr(host, 0, size) || (ip != 0 && ip != 1)) return 0;
    char name[MAX_DNS + 1];
    memcpy(name, host, size);
    name[size] = 0;
    SSL_CTX *ctx = context();
    if (!ctx) return 0;
    SSL_CTX_set_verify(ctx, SSL_VERIFY_PEER, NULL);
    SSL_CTX_set_cert_verify_callback(ctx, verify_chain, NULL);
    Session *s = create_session(ctx);
    SSL_CTX_free(ctx);
    if (!s || !configure_client(s->ssl, name, size, ip)) {
        rk_tls_free((uint64_t)(uintptr_t)s);
        return 0;
    }
    return (uint64_t)(uintptr_t)s;
}

// System roots never need a password. The default PEM callback can prompt on a terminal.
static int reject_password(char *buffer, int size, int writing, void *user) {
    (void)buffer;
    (void)size;
    (void)writing;
    (void)user;
    return -1;
}

static int load_bundle(X509_STORE *store, const uint8_t *data, size_t len) {
    BIO *bio = BIO_new_mem_buf(data, (int)len);
    if (!bio) return 0;
    int loaded = 0;
    for (;;) {
        ERR_clear_error();
        X509 *cert = PEM_read_bio_X509(bio, NULL, reject_password, NULL);
        if (!cert) {
            uint32_t error = ERR_peek_last_error();
            if (ERR_GET_LIB(error) != ERR_LIB_PEM || ERR_GET_REASON(error) != PEM_R_NO_START_LINE) loaded = 0;
            break;
        }
        int ok = X509_STORE_add_cert(store, cert);
        X509_free(cert);
        if (!ok) {
            loaded = 0;
            break;
        }
        loaded = 1;
    }
    BIO_free(bio);
    return loaded;
}

static int add_cert(Session *s, X509_STORE *store, int kind, const uint8_t *data, size_t len) {
    const uint8_t *cursor = data;
    X509 *cert = d2i_X509(NULL, &cursor, (long)len);
    if (!cert || cursor != data + len) {
        X509_free(cert);
        return 0;
    }
    if (kind == DENIED) {
        if (!s->denied) s->denied = sk_X509_new_null();
        if (s->denied && sk_X509_push(s->denied, cert)) return 1;
        X509_free(cert);
        return 0;
    }
    int ok = !store || (kind == ROOT_CA && !X509_check_ca(cert)) || X509_STORE_add_cert(store, cert);
    X509_free(cert);
    return ok;
}

static int add_crl(Session *s, X509_STORE *store, const uint8_t *data, size_t len) {
    const uint8_t *cursor = data;
    X509_CRL *crl = d2i_X509_CRL(NULL, &cursor, (long)len);
    int ok = crl && cursor == data + len && X509_CRL_get0_nextUpdate(crl) &&
             (!store || (X509_STORE_add_crl(store, crl) &&
              X509_VERIFY_PARAM_set_flags(SSL_get0_param(s->ssl), X509_V_FLAG_CRL_CHECK | X509_V_FLAG_CRL_CHECK_ALL)));
    X509_CRL_free(crl);
    return ok;
}

int rk_tls_trust(uint64_t handle, int kind, const uint8_t *data, size_t len) {
    if (!data || !len || len > INT_MAX || kind < ROOT_DER || kind > CRL_DER) return 0;
    Session *s = session(handle);
    // A null handle validates one custom DER input without retaining it.
    if (!s && kind != ROOT_DER && kind != CRL_DER) return 0;
    if (s && (s->started || SSL_is_server(s->ssl))) return 0;
    ERR_clear_error();
    X509_STORE *store = s ? SSL_CTX_get_cert_store(SSL_get_SSL_CTX(s->ssl)) : NULL;
    if (s && !store) return 0;
    int ok;
    if (kind == ROOT_PEM) ok = load_bundle(store, data, len);
    else if (kind == CRL_DER) ok = add_crl(s, store, data, len);
    else ok = add_cert(s, store, kind, data, len);
    ERR_clear_error();
    return ok;
}

static int outcome(Session *s, int result) {
    if (result > 0) return result;
    int error = SSL_get_error(s->ssl, result);
    if (error == SSL_ERROR_WANT_READ) return RK_READ;
    if (error == SSL_ERROR_WANT_WRITE) return RK_WRITE;
    if (error == SSL_ERROR_ZERO_RETURN) return 0;
    uint32_t last = ERR_peek_error();
    ERR_clear_error();
    if (s->fault) return s->fault;
    if (ERR_GET_LIB(last) == ERR_LIB_SSL) {
        if (ERR_GET_REASON(last) == SSL_R_UNSUPPORTED_PROTOCOL) return RK_VERSION;
        if (ERR_GET_REASON(last) == SSL_R_NO_APPLICATION_PROTOCOL) return RK_ALPN;
    }
    return RK_FAILED;
}

int rk_tls_handshake(uint64_t handle) {
    Session *s = session(handle);
    if (!s) return RK_FAILED;
    s->started = 1;
    ERR_clear_error();
    int result = outcome(s, SSL_do_handshake(s->ssl));
    if (result != RK_OK) return result;
    if (SSL_version(s->ssl) != TLS1_3_VERSION) return RK_VERSION;
    const uint8_t *selected = NULL;
    unsigned len = 0;
    SSL_get0_alpn_selected(s->ssl, &selected, &len);
    if (!selected || len != protocols[0] || memcmp(selected, protocols + 1, len)) return RK_ALPN;
    s->ready = 1;
    return RK_OK;
}

int rk_tls_feed(uint64_t handle, const uint8_t *data, size_t len) {
    Session *s = session(handle);
    if (!s || !data || !len || len > MAX_RECORD) return RK_FAILED;
    ERR_clear_error();
    int count = BIO_write(SSL_get_rbio(s->ssl), data, (int)len);
    return count > 0 ? count : RK_FAILED;
}

int rk_tls_drain(uint64_t handle, uint8_t *out, size_t len) {
    Session *s = session(handle);
    if (!s || !out || !len || len > MAX_RECORD) return RK_FAILED;
    ERR_clear_error();
    BIO *bio = SSL_get_wbio(s->ssl);
    if (!BIO_pending(bio)) return 0;
    int count = BIO_read(bio, out, (int)len);
    return count > 0 ? count : RK_FAILED;
}

int rk_tls_read(uint64_t handle, uint8_t *out, size_t len) {
    Session *s = session(handle);
    if (!s || !s->ready || !out || !len || len > MAX_RECORD) return RK_FAILED;
    ERR_clear_error();
    return outcome(s, SSL_read(s->ssl, out, (int)len));
}

int rk_tls_write(uint64_t handle, const uint8_t *data, size_t len) {
    Session *s = session(handle);
    if (!s || !s->ready || !data || !len || len > MAX_RECORD) return RK_FAILED;
    ERR_clear_error();
    return outcome(s, SSL_write(s->ssl, data, (int)len));
}

int rk_tls_shutdown(uint64_t handle) {
    Session *s = session(handle);
    if (!s || !s->ready) return RK_FAILED;
    ERR_clear_error();
    int result = SSL_shutdown(s->ssl);
    // Sending close_notify is enough. A peer cannot hold the local close open.
    return result >= 0 ? RK_OK : outcome(s, result);
}
