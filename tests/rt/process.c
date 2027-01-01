// The C part of std.process where the system answers as it rarely does: an older kernel, no more
// processes or files, a program whose end somebody else has taken. No call leaves a zombie or an
// open file.
#include <signal.h>
#include <sys/types.h>
#include <unistd.h>
long syscall(long number, ...); // unistd.h hides it from strict C11
pid_t fake_fork(void);
int fake_pipe(int ends[2]);
int fake_kill(pid_t pid, int sig);
pid_t fake_getppid(void);
#define syscall fake_syscall
#define fork fake_fork
#define pipe fake_pipe
#define kill fake_kill
#define getppid fake_getppid
#include "t.h"
#undef syscall
#undef fork
#undef pipe
#undef kill
#undef getppid

static bool old_kernel;
static int fork_error, pipes_left = -1; // -1: as many as one likes
static bool orphan;     // the parent of the new process has already ended
static bool slow_start; // the new process takes its time before exec
static int kills;
static pid_t last_kill;

long fake_syscall(long number, ...) {
    va_list args;
    va_start(args, number);
    unsigned long a = va_arg(args, unsigned), b = va_arg(args, unsigned), c = 0;
#ifdef SYS_close_range
    if (number == SYS_close_range) c = va_arg(args, unsigned);
#endif
    va_end(args);
    if (old_kernel) return errno = ENOSYS, -1;
    return syscall(number, a, b, c);
}
pid_t fake_fork(void) {
    if (fork_error) return errno = fork_error, -1;
    return fork();
}
// Only the new process asks for it.
pid_t fake_getppid(void) {
    struct timespec pause = {0, 50000000};
    if (slow_start) nanosleep(&pause, NULL);
    return orphan ? 1 : getppid();
}
int fake_pipe(int ends[2]) {
    if (pipes_left == 0) return errno = EMFILE, -1;
    if (pipes_left > 0) pipes_left--;
    return pipe(ends);
}
int fake_kill(pid_t pid, int sig) {
    kills++;
    last_kill = pid;
    return pid < -1 ? kill(pid, sig) : -1;
}

static int next_fd(void) {
    int fd = open("/dev/null", O_RDONLY);
    close(fd);
    return fd;
}
static bool nothing_is_left(int fd_before) {
    return waitpid(-1, NULL, WNOHANG) == -1 && errno == ECHILD && next_fd() == fd_before;
}
static dif_list *shell(const char *script) {
    dif_str args[] = {DIF_S("sh"), DIF_S("-c"), dif_cstr(script)};
    return dif_list_from(&dif_ty_str, args, 3);
}
// The four texts of the result, joined by `|`, or the reason of the error.
static dif_str result(const char *script, const char *input, int64_t limit) {
    dif_list *args = shell(script), *parts = NULL;
    dif_ioerr e;
    dif_str text;
    if (dif_os_process_run(args, (dif_str){input, (int64_t)strlen(input), NULL}, limit, &parts, &e)) {
        text = dif_list_join(parts, DIF_S("|"));
        dif_list_dec(&dif_ty_str, parts);
    } else {
        text = dif_str_inc(e.reason);
        dif_ioerr_dec(&e);
    }
    dif_list_dec(&dif_ty_str, args);
    return text;
}
#define CHECK_RESULT(script, input, limit, want)          \
    do {                                                  \
        int before = next_fd();                           \
        dif_str got = result(script, input, limit);       \
        CHECK_STR(got, want);                             \
        dif_str_dec(got);                                 \
        CHECK(nothing_is_left(before));                   \
    } while (0)

#define SECOND INT64_C(1000000000)

static void test_ends(void) {
    CHECK_RESULT("cat; echo e >&2", "in", 0, "exit|0|in|e\n");
    CHECK_RESULT("exit 7", "in", 20 * SECOND, "exit|7||");
    CHECK_RESULT("kill -KILL $$", "", 0, "signal|9||");
    CHECK_RESULT("exec sleep 20", "", SECOND / 5, "limit|9||");
    CHECK_RESULT("printf '\\377'", "", 0, "");
}
#ifndef DIF_RT_SHARED // the compiled runtime makes its own calls
// Without close_range and pidfd_open.
static void test_an_older_kernel(void) {
    old_kernel = true;
    int extra = open("/dev/null", O_RDONLY), high = fcntl(extra, F_DUPFD, 40);
    CHECK_RESULT("ls /proc/self/fd", "", 0, "exit|0|0\n1\n2\n3\n|");
    close(extra);
    close(high);
    test_ends();
    old_kernel = false;
}
static void test_what_cannot_start(void) {
    fork_error = EAGAIN;
    CHECK_RESULT("true", "in", 0, strerror(EAGAIN));
    fork_error = 0;
    for (int k = 0; k < 4; k++) {
        pipes_left = k;
        CHECK_RESULT("true", "in", 0, strerror(EMFILE));
    }
    pipes_left = -1;
}
static void test_no_start_without_a_parent(void) {
    orphan = true;
    CHECK_RESULT("echo started", "", 0, "exit|127||");
    orphan = false;
}
static void test_only_a_group_of_its_own_is_killed(void) {
    kills = 0;
    dif_kill_group(-1);
    dif_kill_group(0);
    dif_kill_group(1);
    CHECK(kills == 0);
    CHECK_RESULT("true", "", 20 * SECOND, "exit|0||");
    CHECK(kills == 0);
    CHECK_RESULT("exec sleep 20", "", -1, "limit|9||");
    CHECK(kills == 1 && last_kill < -1);
}
#endif
static bool a_missing_program_is_reported(void) {
    dif_str name = DIF_S("/no/such/program");
    dif_list *args = dif_list_from(&dif_ty_str, &name, 1), *parts = NULL;
    dif_ioerr e = {0};
    bool right = !dif_os_process_run(args, DIF_S("in"), SECOND, &parts, &e) && e.kind == DIF_IO_NOTFOUND;
    dif_ioerr_dec(&e);
    dif_list_dec(&dif_ty_str, args);
    return right;
}
static void test_a_failed_start_leaves_nothing(void) {
    int before = next_fd();
    CHECK(a_missing_program_is_reported());
    CHECK(nothing_is_left(before));
}
// An inherited "ignore" would throw away the end of the program.
static void test_ignored_ends(void) {
    signal(SIGCHLD, SIG_IGN);
    CHECK_RESULT("exit 3", "", 0, "exit|3||");
    CHECK(signal(SIGCHLD, SIG_DFL) == SIG_IGN);
}
static void test_blocked_signals_are_free_again(void) {
    sigset_t one, before;
    sigemptyset(&one);
    sigaddset(&one, SIGUSR1);
    sigprocmask(SIG_BLOCK, &one, &before);
    CHECK_RESULT("exec grep SigBlk /proc/self/status", "", 0, "exit|0|SigBlk:\t0000000000000000\n|");
    sigprocmask(SIG_SETMASK, &before, NULL);
}
static volatile sig_atomic_t alarms;
static void on_alarm(int s) { (void)s; alarms++; }
// Signals that arrive all the time shorten and lengthen nothing.
static void test_interrupted_calls(void) {
    struct sigaction act = {0};
    act.sa_handler = on_alarm;
    sigaction(SIGALRM, &act, NULL);
    sigset_t alarm_only;
    sigemptyset(&alarm_only);
    sigaddset(&alarm_only, SIGALRM);
    pid_t test = getpid(), ticker = fork();
    if (ticker == 0) {
        struct timespec pause = {0, 2000000};
        for (int k = 0; k < 2000 && getppid() == test; k++) kill(test, SIGALRM), nanosleep(&pause, NULL);
        _exit(0);
    }
    slow_start = true;
    dif_str got = result("cat; sleep 0.2; exit 4", "in", 0);
    CHECK_STR(got, "exit|4|in|");
    dif_str_dec(got);
    got = result("exec sleep 20", "", SECOND / 5);
    CHECK_STR(got, "limit|9||");
    dif_str_dec(got);
    CHECK(a_missing_program_is_reported());
    slow_start = false;
    CHECK(alarms > 10);
    kill(ticker, SIGKILL); // ours and not waited for yet
    while (waitpid(ticker, NULL, 0) < 0 && errno == EINTR) {}
}
static void test_a_cut_character_is_left_out(void) {
    CHECK(dif_whole_runes("", 0) == 0);
    CHECK(dif_whole_runes("ab", 2) == 2);
    CHECK(dif_whole_runes("a\xc3", 2) == 1);
    CHECK(dif_whole_runes("a\xc3\xa4", 3) == 3);
    CHECK(dif_whole_runes("a\xe2\x82", 3) == 1);
    CHECK(dif_whole_runes("\xf0\x9f\x98", 3) == 0);
    CHECK(dif_whole_runes("\xf0\x9f\x98\x80", 4) == 4);
    CHECK(dif_whole_runes("a\xff", 2) == 2);
}

int main(void) {
    CHECK(waitpid(-1, NULL, WNOHANG) == -1 && errno == ECHILD);
    alarm(120); // the hard limit of this test
    test_ends();
    test_a_failed_start_leaves_nothing();
    test_ignored_ends();
    test_blocked_signals_are_free_again();
    test_a_cut_character_is_left_out();
#ifndef DIF_RT_SHARED
    test_an_older_kernel();
    test_what_cannot_start();
    test_no_start_without_a_parent();
    test_only_a_group_of_its_own_is_killed();
#endif
    test_interrupted_calls();
    T_DONE();
}
