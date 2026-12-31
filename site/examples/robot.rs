enum MoveErr {
    LowBattery { needed: i64, left: i64 },
}

struct Robot {
    battery: i64,
    x: i64,
}

impl Robot {
    fn new() -> Self {
        Robot { battery: 10, x: 0 }
    }

    fn walk(&mut self, steps: i64) -> Result<(), MoveErr> {
        if steps > self.battery {
            return Err(MoveErr::LowBattery {
                needed: steps,
                left: self.battery,
            });
        }
        self.x += steps;
        self.battery -= steps;
        Ok(())
    }
}

fn main() {
    let mut rob = Robot::new();
    for steps in [4, 5, 3] {
        match rob.walk(steps) {
            Ok(()) => println!("at {}", rob.x),
            Err(MoveErr::LowBattery { needed, left }) => {
                println!("needs {needed}, has {left}")
            }
        }
    }
}
