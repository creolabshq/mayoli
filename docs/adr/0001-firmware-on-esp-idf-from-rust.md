# Build the firmware on ESP-IDF, from Rust

One small chip must run Mayoli's Wi-Fi, encryption, encrypted storage, updates and two-way sound. ESP-IDF already has all of these, and M5Stack's own StackChan firmware uses it, so we build on it from Rust through the `esp-idf-svc` and `esp-idf-hal` crates. Everything that does not need the hardware lives in a portable core. The simulator runs that same core, and only the StackChan adapter depends on ESP-IDF.

## Considered Options

- **`esp-hal`**: pure Rust with lighter tools. Its Wi-Fi is a release candidate without WPA3, and its sound interface is unstable. It has no encrypted store for credentials and no check for signed updates.
- **ESP-IDF v5.5**: Rust already runs on StackChan with it. It gets fixes until January 2028, and v6.1 until February 2029. M5Stack's firmware already uses v6.1.
- **Sound in C or C++**: it already works on StackChan. It adds a second language to our code and a second owner for the bus that the robot's chips share.

## Consequences

- We start on ESP-IDF v6.1. The conversation prototype must confirm it before anyone flashes a tester's robot, because a return to v5.5 then needs a USB cable.
- The core takes events and returns actions. It uses no hardware, network, clock or Rust standard library, and no message from the server can make it start a recording.
- The simulator is one web page. The desktop app opens it in the browser and has no simulator window.
- Espressif's radio libraries are the only closed code. Echo cancellation on the robot would need another closed library, so the robot stops its voice before it listens.
- We reopen this decision only for a fault in ESP-IDF or its Rust crates that the prototype can reproduce and cannot work around. `esp-hal` is then the first candidate.
