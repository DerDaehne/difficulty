#ifndef DIF_TLS_H
#define DIF_TLS_H
// TLS for a connection of dif_rt.h. It is an object of its own (dif_tls.c with the library in
// mbedtls/), which only a program that names dif_tls_start links: the runtime reaches it through
// these pointers alone.
typedef struct dif_tls dif_tls;
struct dif_tls {
    // Goes on with the handshake. 0: the server is who it says it is. The errno EPROTO: `reason`.
    int (*greet)(dif_tls *tls);
    // Like recv and send on a socket that does not wait: after the errno EAGAIN `wait` has the
    // events to poll for. Reading gives 0 only if the other side said that it ends.
    ssize_t (*read)(dif_tls *tls, char *to, size_t room);
    ssize_t (*write)(dif_tls *tls, const char *from, size_t count);
    void (*close)(dif_tls *tls); // the socket stays open
    short wait;
    char reason[512];
};
// The client side for `host` on a connected socket; NULL: no memory.
__attribute__((visibility("default"))) dif_tls *dif_tls_start(int fd, const char *host);
#endif
