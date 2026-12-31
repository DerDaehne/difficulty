#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>

typedef struct {
    int64_t battery;
    int64_t x;
} Robot;

typedef struct {
    int64_t needed;
    int64_t left;
} LowBattery;

// Fills *err if the battery is too low.
static bool robot_walk(
    Robot *robot, int64_t steps,
    LowBattery *err) {
    if (steps > robot->battery) {
        *err = (LowBattery){steps, robot->battery};
        return false;
    }
    robot->x += steps;
    robot->battery -= steps;
    return true;
}

int main(void) {
    Robot rob = {.battery = 10, .x = 0};
    const int64_t trips[] = {4, 5, 3};
    for (size_t i = 0; i < 3; i++) {
        LowBattery err;
        if (robot_walk(&rob, trips[i], &err)) {
            printf("at %lld\n",
                   (long long)rob.x);
        } else {
            printf("needs %lld, has %lld\n",
                   (long long)err.needed,
                   (long long)err.left);
        }
    }
    return 0;
}
