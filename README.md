# Tic-Tac-Toe Contactless Game

This project brings the timeless fun of Tic-Tac-Toe to life with a touchless, futuristic twist, letting you play the classic game using your bare hands.

## Short Description

This project implements a two-player Tic-Tac-Toe game on a 16×16 LED Matrix display built from 4 MAX7219-driven 8×8 matrices. The game offers two game input modes:

- **Button Mode**: Navigate and place your mark (X / O) using push buttons.
- **Sensor Mode**: Three ultrasonic sensors map hand distance to rows. Each sensor selects the corresponding row on its assigned column; pressing the place button confirms the move.

A scrolling welcome screen invites you to choose the mode at startup.

A passive buzzer provides audio feedback for moves and game events.

## Requirements

### Hardware

- **Microcontroller**: 2 x Raspberry Pi Pico 2W (one for debugging)
- **Display**: 4 × 8×8 LED matrices with MAX7219 drivers
- **Sensors**: 3 × HC-SR04P ultrasonic distance sensors
- **Input Buttons**: 2 × Push Buttons (navigation & place)
- **Buzzer**: Piezo buzzer with PWM control
- **Misc**: Breadboard, jumper wires, cardboard for mounting and hiding components

The 4 x MAX7219 8x8 LED Matrix modules are separately connected to the microcontroller. All four matrices share the same DIN and CLK lines (SPI bus). Each matrix has its own Chip Select (CS) line, allowing the Raspberry Pi Pico to control them independently via SPI. 

Three HC-SR04P ultrasonic sensors detect hand proximity, allowing players to choose the row and column of the cell without touching anything. Each sensor uses a TRIG and ECHO pin for distance measurement, which is processed to determine the selected row based on hand position. Each sensor corresponds to a specific column on the matrix, allowing for intuitive selection of grid positions. Sensor 1 - column 3, Sensor 2 - column 1, Sensor 3 - column 2. Sensor 1 and 2 are inverted, so the closest row is Row 3, and the furthest is Row 1. Sensor 3 is not inverted, so the closest row is Row 1, and the furthest is Row 3.

Two push buttons are used for user interaction:
- **Place Button**: Confirms the selected cell and places the player's mark (X or O).
- **Navigation Button**: Cycles through the available cells in the matrix, allowing players to select their desired position before confirming with the Place Button. (used only in Button Game Mode).

A passive buzzer with PWM control generates sound effects, enhancing user feedback and engagement.

All the hardware components are mounted on a cardboard base, with the LED matrices arranged to form a 16x16 grid. The sensors are positioned on the sides of the matrices to detect hand movements, and the buttons are easily accessible for player interaction. All wires are are hidden under the cardboard to create a clean and user-friendly interface.

#### Hardware Diagram
![Hardware Diagram](diagrams/hardware_diagram.svg)

#### KiCad Schematic
![KiCad Schematic](diagrams/kicad_schematic.svg)

### Software

- **Toolchain**: Rust with `cargo`
- **Embedded Framework**: Embassy for Raspberry Pi Pico 2W
- **Rust Crates**:
  - `embassy-rp`
  - `embassy-executor`
  - `embassy-time`
  - `defmt`, `defmt-rtt`
  - `panic-probe`
- **Flashing**: `probe-rs`

- **Initialization** (`main`):
  - Configure SPI (1 MHz, Mode 0) for MAX7219
  - Initialize CS pins, buttons, sensors, buzzer
  - Set MAX7219 registers: shutdown, display-test, scan-limit, intensity
  - Initialize push buttons and sensors
  - Initialize buzzer with PWM
- **Welcome Screen**: `select_mode` renders a scrolling message across the full 16×16 grid.
- **Input Handling**:
  - **Buttons**: Debounced reads on navigation/place pins
  - **Sensors**: Take 7 distance samples, vote on the most consistent row (minimum 4), and resolve conflicts with majority logic
- **Game Logic**:
  - Convert selected row/column into a cell index
  - Update the display via `draw_board_fb` function
  - After each move, evaluate win/draw conditions
- **Feedback**:
  - Buzzer beep on a successful placement
  - Victory animation on game end

The program begins by initializing the SPI bus and configuring four chip-select pins for four MAX7219 LED matrix displays. It also sets up buttons (navigation and placement), three distance sensors (trigger/echo pins), and a buzzer via PWM.

All four displays are initialized and cleared.
The user is prompted to select a game mode (basic button control or sensor-based control). This is done by scrolling text across the displays and checking which button is pressed (`select_mode` function).

The main loop starts a Tic-Tac-Toe game using the selected mode (buttons or sensors). After each game, it updates the score, shows a winner/score screen, and waits before restarting the loop.

#### Software Diagram
![Software Diagram](diagrams/software_diagram.svg)

#### Display Functions
`init_max7219` Initializes each MAX7219 display by sending the required setup commands via SPI.

`clear_all` Clears all LED matrices by writing zeroes to all registers on all four displays.

`push_fb` Transfers the current 16x16 framebuffer to the displays. This function breaks the framebuffer up by physical matrix and row, sending the right chunk of data to the correct chip.

`set_fb_pixel` Lights up a specific pixel in the 16x16 logical framebuffer, accounting for each matrix’s orientation and mapping.

#### Game Logic Functions
`play_tic_tac_toe` Main gameplay function for button-controlled Tic-Tac-Toe. It handles board state, player turns, navigation and placement (button polling), and winner detection.

`play_tic_tac_toe_proximity` Like the above, but uses the three distance sensors to “vote” for which cell is selected. Uses the `choose_cell` function to interpret sensor readings.

`choose_cell` Determines which Tic-Tac-Toe cell the user is “pointing at” by interpreting the three distance sensor readings. This function is crucial to the sensor-based mode: it decides how to map sensor input to the 3x3 game board.

`measure_distance` Reads the distance from a sensor by sending a pulse and timing the echo, returning the measured distance in centimeters.

`next_free` Finds the next empty cell on the board, used for cursor navigation in button mode.

`draw_board_fb`, `draw_symbol_fb`, `draw_char_fb`, `draw_digit_fb` These functions render the game board, symbols (X/O), and text/numbers into the framebuffer for display.

#### Feedback & Sound Functions
`beep` Produces a short beep on the buzzer for feedback, e.g., on button press or symbol placement.

`play_line_effect` Plays a sound effect when a player wins (winning line drawn).

`play_melody` Plays a victory melody (“Ode to Joy” fragment) when the game is won.

## Usage

1. Build and flash with:
   ```bash
   cargo build
   cargo run
   ```
2. Choose **Buttons** or **Sensors** when welcome screen is displayed.
3. For **Button Mode**:
   - Use the navigation button (RED) to cycle through cells.
   - Press the place button (BLUE) to confirm your move.
4. For **Sensor Mode**:
   - Move your finger above your desired cell to select it.
   - Press the place button (BLUE) to confirm your move.
5. Play Tic-Tac-Toe until a player wins or the game ends in a draw!