// The C part of std.time: a signal that arrives in a wait does not shorten it.
#include "t.h"
#include <sys/time.h>

static volatile sig_atomic_t alarms;
static void on_alarm(int s) { (void)s; alarms++; }

int main(void) {
    struct sigaction act = {0};
    act.sa_handler = on_alarm;
    CHECK(sigaction(SIGALRM, &act, NULL) == 0);
    struct itimerval every = {{0, 5000}, {0, 5000}}, never = {{0, 0}, {0, 0}};
    int64_t start = dif_os_clock(CLOCK_MONOTONIC, 1, 1);
    CHECK(setitimer(ITIMER_REAL, &every, NULL) == 0);
    dif_os_sleep(40000000);
    CHECK(setitimer(ITIMER_REAL, &never, NULL) == 0);
    CHECK(dif_os_clock(CLOCK_MONOTONIC, 1, 1) - start >= 40000000);
    CHECK(alarms > 0);
    T_DONE();
}
