// The C part of std.http. Names go through this file, so that no test asks a real name server.
#define getaddrinfo fake_getaddrinfo
#define freeaddrinfo fake_freeaddrinfo
#include "t.h"
#include <arpa/inet.h>
#include <netinet/in.h>

static int64_t in_ms(int64_t ms) { return dif_monotonic() + ms * 1000000; }

static void test_read_and_write(void) {
    int pair[2];
    CHECK(socketpair(AF_UNIX, SOCK_STREAM, 0, pair) == 0);
    for (int i = 0; i < 2; i++) fcntl(pair[i], F_SETFL, O_NONBLOCK);
    int64_t line[2] = {dif_net_line(pair[0]), dif_net_line(pair[1])};
    dif_ioerr e;
    dif_list *bytes = NULL;
    dif_str text;
    dif_list_dec(&dif_ty_u8, dif_os_net_write(line[0], DIF_S("a\0\xC3"), 10, in_ms(1000)));
    CHECK(dif_os_net_read(line[1], in_ms(1000), &bytes, &e) && dif_list_len(bytes) == 3);
    CHECK(!dif_os_net_text(bytes, &text, &e) && e.kind == DIF_IO_INVALID_UTF8);
    dif_ioerr_dec(&e);
    uint8_t last;
    dif_list_pop(&dif_ty_u8, &bytes, &last);
    CHECK(dif_os_net_text(bytes, &text, &e) && text.n == 2 && memcmp(text.p, "a\0", 2) == 0);
    dif_str_dec(text);
    dif_list_dec(&dif_ty_u8, bytes);

    int64_t start = dif_monotonic();
    CHECK(!dif_os_net_read(line[1], start + 50000000, &bytes, &e) && dif_monotonic() >= start + 50000000);
    dif_ioerr_dec(&e);
    dif_buf b = dif_buf_new();
    for (int i = 0; i < 500000; i++) dif_put_i64(&b, 1234567);
    dif_str large = dif_take(&b); // more than the system takes while nobody reads
    start = dif_monotonic();
    CHECK(write(pair[1], "early", 5) == 5);
    bytes = dif_os_net_write(line[0], large, 10, start + 50000000);
    CHECK(dif_list_len(bytes) == 5 && dif_monotonic() >= start + 50000000);
    dif_list_dec(&dif_ty_u8, bytes);
    CHECK(write(pair[1], "too much", 8) == 8);
    bytes = dif_os_net_write(line[0], large, 7, in_ms(60000)); // stops at once
    CHECK(dif_list_len(bytes) == 8);
    dif_list_dec(&dif_ty_u8, bytes);
    dif_os_net_close(line[1]);
    dif_list_dec(&dif_ty_u8, dif_os_net_write(line[0], large, 10, in_ms(1000))); // no SIGPIPE
    dif_str_dec(large);
    dif_os_net_close(line[0]);

    CHECK(socketpair(AF_UNIX, SOCK_STREAM, 0, pair) == 0);
    close(pair[0]);
    line[1] = dif_net_line(pair[1]);
    CHECK(dif_os_net_read(line[1], in_ms(1000), &bytes, &e) && dif_list_len(bytes) == 0);
    dif_os_net_close(line[1]);
}

#ifndef DIF_RT_SHARED // the object calls the system itself
static int name_error;              // what the name server answers; 0: the addresses
static struct sockaddr_in places[10]; // where the name leads
static struct addrinfo entries[10];

int fake_getaddrinfo(const char *name, const char *service, const struct addrinfo *wanted, struct addrinfo **out) {
    CHECK(strcmp(name, "test.example") == 0 && strcmp(service, "80") == 0);
    CHECK(wanted->ai_socktype == SOCK_STREAM);
    *out = entries;
    return name_error;
}
void fake_freeaddrinfo(struct addrinfo *list) { CHECK(list == entries); }

static void lead_to(const int *ports, int n) {
    for (int i = 0; i < n; i++) {
        places[i] = (struct sockaddr_in){.sin_family = AF_INET, .sin_port = htons((uint16_t)ports[i])};
        places[i].sin_addr.s_addr = htonl(INADDR_LOOPBACK);
        entries[i] = (struct addrinfo){.ai_family = AF_INET, .ai_socktype = SOCK_STREAM,
                                       .ai_addr = (struct sockaddr *)&places[i], .ai_addrlen = sizeof places[i],
                                       .ai_next = i + 1 < n ? &entries[i + 1] : NULL};
    }
}
static int port_of(int fd) {
    struct sockaddr_in a;
    socklen_t size = sizeof a;
    CHECK(getsockname(fd, (struct sockaddr *)&a, &size) == 0);
    return ntohs(a.sin_port);
}
static int listener(int backlog) {
    struct sockaddr_in a = {.sin_family = AF_INET};
    a.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    int fd = socket(AF_INET, SOCK_STREAM, 0);
    CHECK(fd >= 0 && bind(fd, (struct sockaddr *)&a, sizeof a) == 0 && listen(fd, backlog) == 0);
    return fd;
}
// A port that takes no more connections and does not say so, like an address without a way to it.
static int dead_port(int *fd, int filling[3]) {
    *fd = listener(0);
    struct sockaddr_in a;
    socklen_t size = sizeof a;
    getsockname(*fd, (struct sockaddr *)&a, &size);
    for (int i = 0; i < 3; i++) {
        filling[i] = socket(AF_INET, SOCK_STREAM, 0);
        fcntl(filling[i], F_SETFL, O_NONBLOCK);
        (void)!connect(filling[i], (struct sockaddr *)&a, size);
    }
    return port_of(*fd);
}
static int closed_port(void) {
    int fd = listener(1), port = port_of(fd);
    close(fd);
    return port;
}
static int open_fds(void) {
    int n = 0;
    for (int fd = 0; fd < 200; fd++) n += fcntl(fd, F_GETFD) >= 0;
    return n;
}
// Returns the connection or -1; *kind is then the kind of the error.
static int64_t opened(int64_t end, int *kind) {
    int64_t line = -1;
    dif_ioerr e;
    if (dif_os_net_open(DIF_S("test.example"), 80, end, &line, &e)) return line;
    *kind = e.kind;
    dif_ioerr_dec(&e);
    return -1;
}

static void test_dead_addresses_do_not_use_up_the_time(void) {
    int dead_fd, filling[3], kind, before = open_fds();
    int dead = dead_port(&dead_fd, filling), good_fd = listener(5), good = port_of(good_fd), others = open_fds();
    lead_to((int[]){dead, dead, good}, 3);
    int64_t start = dif_monotonic(), line = opened(in_ms(20000), &kind), took = dif_monotonic() - start;
    CHECK(line >= 0 && took >= 400 * INT64_C(1000000) && took < 5000 * INT64_C(1000000));
    struct sockaddr_in peer;
    socklen_t size = sizeof peer;
    CHECK(getpeername(DIF_LINE(line)->fd, (struct sockaddr *)&peer, &size) == 0 && ntohs(peer.sin_port) == good);
    CHECK(fcntl((int)line, F_GETFD) & FD_CLOEXEC);
    dif_os_net_close(line);
    CHECK(open_fds() == others);

    // one that refuses costs no time at all
    lead_to((int[]){closed_port(), closed_port(), good}, 3);
    start = dif_monotonic(), line = opened(in_ms(20000), &kind), took = dif_monotonic() - start;
    CHECK(line >= 0 && took < 200 * INT64_C(1000000));
    dif_os_net_close(line);

    // more dead ones than are tried at once
    lead_to((int[]){dead, dead, dead, dead, dead, dead, dead, dead, dead, good}, 10);
    start = dif_monotonic();
    CHECK(opened(in_ms(300), &kind) == -1 && kind == DIF_IO_OTHER);
    took = dif_monotonic() - start;
    CHECK(took >= 300 * INT64_C(1000000) && took < 3000 * INT64_C(1000000));
    CHECK(open_fds() == others);
    for (int i = 0; i < 3; i++) close(filling[i]);
    close(dead_fd);
    close(good_fd);
    CHECK(open_fds() == before);
}

static void test_why_there_is_no_connection(void) {
    int kind = -1;
    lead_to((int[]){closed_port()}, 1);
    CHECK(opened(in_ms(5000), &kind) == -1 && kind == DIF_IO_OTHER);
    CHECK(opened(in_ms(-1), &kind) == -1 && kind == DIF_IO_OTHER);
    name_error = EAI_NONAME;
    CHECK(opened(in_ms(5000), &kind) == -1 && kind == DIF_IO_NOTFOUND);
    name_error = EAI_AGAIN; // the name server is silent: nobody knows whether the name exists
    CHECK(opened(in_ms(5000), &kind) == -1 && kind == DIF_IO_OTHER);
    name_error = 0;
}
#endif

int main(void) {
    test_read_and_write();
#ifndef DIF_RT_SHARED
    test_dead_addresses_do_not_use_up_the_time();
    test_why_there_is_no_connection();
#endif
    T_DONE();
}
