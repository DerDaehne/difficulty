// TLS 1.2 and 1.3 for the client side of a connection, with Mbed TLS (see mbedtls/README.md).
// The certificate of the server is always checked, its name included; nothing turns that off.
#include <errno.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <poll.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/types.h>

#include "mbedtls/ssl.h"
#include "mbedtls/x509_crt.h"
#include "psa/crypto.h"

#include "dif_tls.h"

typedef struct {
    dif_tls calls; // first: the runtime knows only this part
    int fd;
    bool ready; // the library has everything for the handshake
    bool self_signed;
    char host[MBEDTLS_SSL_MAX_HOST_NAME_LEN + 2]; // room for one that the library refuses as too long
    mbedtls_ssl_context ssl;
    mbedtls_ssl_config config;
} tls_client;

// ---- the certificates of this computer ----

#ifndef DIF_TLS_STORES // the tests put their own in
#define DIF_TLS_STORES                                                     \
    "/etc/ssl/certs/ca-certificates.crt", /* Debian, Arch, Alpine, NixOS */ \
    "/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem", /* Fedora */      \
    "/etc/pki/tls/certs/ca-bundle.crt", /* older Fedora */                 \
    "/etc/ssl/ca-bundle.pem", /* openSUSE */                               \
    "/etc/ssl/cert.pem"
#define DIF_TLS_FOLDER "/etc/ssl/certs"
#endif

// Read once for the whole program, at its first https connection.
static mbedtls_x509_crt dif_tls_roots;

static bool has_roots(void) { return dif_tls_roots.raw.p != NULL; }

// A certificate that cannot be read is skipped; the others of the file count.
static bool read_roots(char *reason, size_t room) {
    if (has_roots()) return true;
    const char *chosen = getenv("SSL_CERT_FILE");
    if (chosen && *chosen) {
        (void)mbedtls_x509_crt_parse_file(&dif_tls_roots, chosen);
        if (!has_roots()) snprintf(reason, room, "no certificates found in %.300s, which the variable SSL_CERT_FILE names", chosen);
        return has_roots();
    }
    static const char *const stores[] = {DIF_TLS_STORES};
    size_t count = sizeof stores / sizeof *stores;
    for (size_t i = 0; i < count && !has_roots(); i++) (void)mbedtls_x509_crt_parse_file(&dif_tls_roots, stores[i]);
    if (!has_roots()) (void)mbedtls_x509_crt_parse_path(&dif_tls_roots, DIF_TLS_FOLDER);
    if (has_roots()) return true;
    int used = snprintf(reason, room, "no certificates found on this computer, install the package ca-certificates; looked in ");
    for (size_t i = 0; i < count && used < (int)room; i++) used += snprintf(reason + used, room - (size_t)used, "%s, ", stores[i]);
    if (used < (int)room) snprintf(reason + used, room - (size_t)used, "%s", DIF_TLS_FOLDER);
    return false;
}

// ---- the socket ----

static int to_socket(void *of, const unsigned char *from, size_t count) {
    tls_client *c = of;
    ssize_t n = send(c->fd, from, count, MSG_NOSIGNAL);
    if (n >= 0) return (int)n;
    c->calls.wait = POLLOUT;
    return errno == EAGAIN || errno == EWOULDBLOCK || errno == EINTR ? MBEDTLS_ERR_SSL_WANT_WRITE : PSA_ERROR_COMMUNICATION_FAILURE;
}
static int from_socket(void *of, unsigned char *to, size_t room) {
    tls_client *c = of;
    ssize_t n = recv(c->fd, to, room, 0);
    if (n >= 0) return (int)n;
    c->calls.wait = POLLIN;
    return errno == EAGAIN || errno == EWOULDBLOCK || errno == EINTR ? MBEDTLS_ERR_SSL_WANT_READ : PSA_ERROR_COMMUNICATION_FAILURE;
}
static bool must_wait(int result) { return result == MBEDTLS_ERR_SSL_WANT_READ || result == MBEDTLS_ERR_SSL_WANT_WRITE; }

// ---- the handshake ----

// Only notes what the sentence of an error needs; what the library found wrong stays wrong.
static int note_certificate(void *of, mbedtls_x509_crt *crt, int depth, uint32_t *wrong) {
    (void)wrong;
    tls_client *c = of;
    if (depth == 0)
        c->self_signed = crt->issuer_raw.len == crt->subject_raw.len && memcmp(crt->issuer_raw.p, crt->subject_raw.p, crt->subject_raw.len) == 0;
    return 0;
}

// The first error of the library, or 0.
static int prepare(tls_client *c) {
    static const char *const protocols[] = {"http/1.1", NULL};
    int failed = mbedtls_ssl_config_defaults(&c->config, MBEDTLS_SSL_IS_CLIENT, MBEDTLS_SSL_TRANSPORT_STREAM, MBEDTLS_SSL_PRESET_DEFAULT);
    if (failed) return failed;
    mbedtls_ssl_conf_min_tls_version(&c->config, MBEDTLS_SSL_VERSION_TLS1_2);
    mbedtls_ssl_conf_max_tls_version(&c->config, MBEDTLS_SSL_VERSION_TLS1_3);
    mbedtls_ssl_conf_authmode(&c->config, MBEDTLS_SSL_VERIFY_REQUIRED);
    mbedtls_ssl_conf_ca_chain(&c->config, &dif_tls_roots, NULL);
    mbedtls_ssl_conf_verify(&c->config, note_certificate, c);
    failed = mbedtls_ssl_conf_alpn_protocols(&c->config, (const char **)protocols);
    if (!failed) failed = mbedtls_ssl_setup(&c->ssl, &c->config);
    if (!failed) failed = mbedtls_ssl_set_hostname(&c->ssl, c->host);
    mbedtls_ssl_set_bio(&c->ssl, c, to_socket, from_socket, NULL);
    return failed;
}

// All that is wrong with the certificate, as the end of a sentence.
static void say_what_is_wrong(const tls_client *c, uint32_t wrong, char *to, size_t room) {
    const struct { uint32_t flag; const char *text; } known[] = {
        {MBEDTLS_X509_BADCERT_NOT_TRUSTED, c->self_signed ? "is signed by itself" : "comes from an issuer that this computer does not know"},
        {MBEDTLS_X509_BADCERT_CN_MISMATCH, "is for another name"},
        {MBEDTLS_X509_BADCERT_EXPIRED, "has expired"},
        {MBEDTLS_X509_BADCERT_FUTURE, "is not valid yet (or the clock of this computer is wrong)"},
        {MBEDTLS_X509_BADCERT_MISSING, "is missing"},
        {MBEDTLS_X509_BADCERT_BAD_MD | MBEDTLS_X509_BADCERT_BAD_PK | MBEDTLS_X509_BADCERT_BAD_KEY, "is signed in a way that is too weak"},
        {MBEDTLS_X509_BADCERT_KEY_USAGE | MBEDTLS_X509_BADCERT_EXT_KEY_USAGE | MBEDTLS_X509_BADCERT_NS_CERT_TYPE, "is not for a server"},
    };
    int used = snprintf(to, room, "its certificate ");
    const char *between = "";
    for (size_t i = 0; i < sizeof known / sizeof *known && used < (int)room; i++) {
        if (!(wrong & known[i].flag)) continue;
        used += snprintf(to + used, room - (size_t)used, "%s%s", between, known[i].text);
        between = " and ";
    }
    if (!*between && used < (int)room) snprintf(to + used, room - (size_t)used, "is not valid");
}

// What an alert of the server says, and no more: it does not tell why. NULL: only its number helps.
static const char *meaning(int alert) {
    switch (alert) {
    case MBEDTLS_SSL_ALERT_MSG_HANDSHAKE_FAILURE:
        return "the server accepts nothing that this program offers: TLS 1.2 and 1.3 with modern encryption, and no certificate of its own";
    case MBEDTLS_SSL_ALERT_MSG_INSUFFICIENT_SECURITY:
        return "the server wants stronger encryption than this program offers";
    case MBEDTLS_SSL_ALERT_MSG_INTERNAL_ERROR:
        return "the server reports an error of its own";
    case MBEDTLS_SSL_ALERT_MSG_UNRECOGNIZED_NAME:
        return "the server does not know this name";
    case MBEDTLS_SSL_ALERT_MSG_NO_APPLICATION_PROTOCOL:
        return "the server does not speak HTTP/1.1";
    default:
        return NULL;
    }
}

static int refuse(tls_client *c, int result) {
    char *to = c->calls.reason;
    size_t room = sizeof c->calls.reason;
    int alert = result == MBEDTLS_ERR_SSL_FATAL_ALERT_MESSAGE ? mbedtls_ssl_get_fatal_alert(&c->ssl) : 0;
    if (alert == MBEDTLS_SSL_ALERT_MSG_PROTOCOL_VERSION) result = MBEDTLS_ERR_SSL_BAD_PROTOCOL_VERSION;
    switch (result) {
    case MBEDTLS_ERR_X509_CERT_VERIFY_FAILED:
        say_what_is_wrong(c, mbedtls_ssl_get_verify_result(&c->ssl), to, room);
        break;
    case MBEDTLS_ERR_SSL_FATAL_ALERT_MESSAGE:
        if (meaning(alert)) snprintf(to, room, "%s", meaning(alert));
        else snprintf(to, room, "the server refuses the handshake (TLS alert %d)", alert);
        break;
    case MBEDTLS_ERR_SSL_BAD_PROTOCOL_VERSION:
        snprintf(to, room, "the server speaks neither TLS 1.2 nor TLS 1.3");
        break;
    case MBEDTLS_ERR_SSL_INVALID_RECORD:
    case MBEDTLS_ERR_SSL_UNEXPECTED_RECORD:
        snprintf(to, room, "what the server answers is not TLS");
        break;
    case MBEDTLS_ERR_SSL_CONN_EOF:
    case PSA_ERROR_COMMUNICATION_FAILURE:
        snprintf(to, room, "the server ended the connection during the handshake");
        break;
    case PSA_ERROR_INSUFFICIENT_ENTROPY:
        snprintf(to, room, "this computer gives no random numbers");
        break;
    default:
        snprintf(to, room, "the handshake failed (error -0x%04X of Mbed TLS)", (unsigned)-result);
    }
    return EPROTO;
}

static int greet(dif_tls *tls) {
    tls_client *c = (tls_client *)tls;
    if (!c->ready) {
        // no randomness, no keys: the library then refuses all work
        int failed = psa_crypto_init();
        if (failed) return refuse(c, failed);
        if (!read_roots(c->calls.reason, sizeof c->calls.reason)) return EPROTO;
        failed = prepare(c);
        if (failed) return refuse(c, failed);
        c->ready = true;
    }
    int result = mbedtls_ssl_handshake(&c->ssl);
    if (must_wait(result)) return EAGAIN;
    if (result == 0 && mbedtls_ssl_get_verify_result(&c->ssl) != 0) result = MBEDTLS_ERR_X509_CERT_VERIFY_FAILED;
    return result ? refuse(c, result) : 0;
}

// ---- afterwards ----

static ssize_t counted(int result) {
    if (result >= 0) return result;
    errno = must_wait(result) ? EAGAIN : EPROTO;
    return -1;
}
// A connection that just ends may have been cut off by anyone: an error, unlike a proper end.
static ssize_t read_some(dif_tls *tls, char *to, size_t room) {
    int result = mbedtls_ssl_read(&((tls_client *)tls)->ssl, (unsigned char *)to, room);
    if (result == MBEDTLS_ERR_SSL_PEER_CLOSE_NOTIFY) return 0;
    if (result == 0) result = MBEDTLS_ERR_SSL_CONN_EOF;
    return counted(result);
}
static ssize_t write_some(dif_tls *tls, const char *from, size_t count) {
    return counted(mbedtls_ssl_write(&((tls_client *)tls)->ssl, (const unsigned char *)from, count));
}
static void finish(dif_tls *tls) {
    tls_client *c = (tls_client *)tls;
    // one try: nobody waits for a server that no longer reads
    if (c->ready) (void)mbedtls_ssl_close_notify(&c->ssl);
    mbedtls_ssl_free(&c->ssl);
    mbedtls_ssl_config_free(&c->config);
    free(c);
}

dif_tls *dif_tls_start(int fd, const char *host) {
    tls_client *c = calloc(1, sizeof *c);
    if (!c) return NULL;
    c->calls = (dif_tls){.greet = greet, .read = read_some, .write = write_some, .close = finish};
    c->fd = fd;
    // the request follows the end of the handshake at once: otherwise it waits 40 ms for a receipt
    int yes = 1;
    (void)setsockopt(fd, IPPROTO_TCP, TCP_NODELAY, &yes, sizeof yes);
    // `example.com.` is the same server, and certificates name it without the last dot
    size_t length = strnlen(host, sizeof c->host - 1);
    if (length > 1 && host[length - 1] == '.') length--;
    memcpy(c->host, host, length);
    mbedtls_ssl_init(&c->ssl);
    mbedtls_ssl_config_init(&c->config);
    return &c->calls;
}
