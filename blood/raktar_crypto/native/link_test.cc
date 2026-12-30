#include <openssl/service_indicator.h>
#include <openssl/ssl.h>

#include <cstdio>
#include <cstring>

// The product uses only libcrypto until the transport migration.
int main(int argc, char **argv) {
    if (argc != 2 || std::strcmp(AWSLC_VERSION_STRING, argv[1]) != 0) return 1;
    if (std::strcmp(awslc_version_string(), argv[1]) != 0) return 1;
    SSL_CTX *context = SSL_CTX_new(TLS_method());
    if (!context) return 1;
    SSL_CTX_free(context);
    std::printf("%s static libssl and libcrypto linked.\n", argv[1]);
    return 0;
}
