# Keep a hand on the robot to talk

Children pause, repeat and correct themselves more than adults, and a family must see when the robot listens. So a child keeps a hand on top of the robot's head to talk, and the microphone is on only during this press. Lifting the hand ends the speech, so the server never has to guess from a silence that the child has finished.

## Considered Options

- **Press once, then wait for a silence**: the hands stay free, and M5Stack's own firmware works this way. A pause can cut the child off, every reply waits for the silence, and the microphone stays on after the press.
- **Press once to start and once to end**: the hands stay free, and the child can hesitate. The microphone stays on when the child forgets the second press.
- **The screen instead of the head**: a touch screen is familiar. The hand hides the face, covers the microphones and pushes the head back.

## Consequences

- A child who cannot keep a hand on the robot cannot talk to it in V1. Any other gesture needs a new rule for the microphone.
- The head stays still while a hand is on it.
- The screen is free for Stop, which ends the conversation. A tap on the head only silences the companion.
- No source says if the head sensor still detects a hand after 30 seconds, the longest press. We test this on the robot first. If it fails, we choose the place again.
