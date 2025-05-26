#![no_std]
#![no_main]

use defmt::*;
use embassy_executor::Spawner;
use embassy_rp::spi::{Config as SpiConfig, Spi, Phase, Polarity};
use embassy_time::{Timer, Duration, Instant};
use embassy_rp::gpio::{Level, Output, Input, Pull};
use embassy_rp::pwm::{Pwm, Config as PwmConfig};
use {defmt_rtt as _, panic_probe as _};

// MAX7219 register addresses
const REG_DECODE_MODE: u8 = 0x09;
const REG_INTENSITY: u8 = 0x0A;
const REG_SCAN_LIMIT: u8 = 0x0B;
const REG_SHUTDOWN: u8 = 0x0C;
const REG_DISPLAY_TEST: u8 = 0x0F;

// Text to scroll on startup
const START_TEXT: &str = "CHOOSE GAME MODE BTN RED = BASIC BTN BLUE = SENSORS";
const OFF_WIDTH: usize = START_TEXT.len() * 4;
const OFF_HEIGHT: usize = 5;

// Distance sensor constants for each sensor
// for sensor 1 & 2, the rows are inverted:
const ROW_0_MIN: u32 =  9;
const ROW_0_MAX: u32 =  12;
const ROW_1_MIN: u32 =  5;
const ROW_1_MAX: u32 =  9;
const ROW_2_MIN: u32 =  2;
const ROW_2_MAX: u32 =  5;
// for sensor 3, the rows are normal:
const ROW_0_S3_MIN: u32 =  2;
const ROW_0_S3_MAX: u32 =  5;
const ROW_1_S3_MIN: u32 = 5;
const ROW_1_S3_MAX: u32 = 8;
const ROW_2_S3_MIN: u32 = 8;
const ROW_2_S3_MAX: u32 = 11;

// how many samples to keep in the vote window for choosing a cell
const SAMPLE_COUNT: usize = 7;
// minimum votes required to actually pick a cell
const SAMPLE_MIN: usize = 4;
// how much the sensor 1 & 2 must agree to pick sensor 3
const APPROX_MARGIN: u32 = 2;

#[embassy_executor::main]
async fn main(_spawner: Spawner) {
    info!("Tic-Tac-Toe starting...");
    let p = embassy_rp::init(Default::default());

    // configure SPI for MAX7219 each one has its own CS pin
    let clk = p.PIN_2;
    let din = p.PIN_3;
    let mut cs1 = Output::new(p.PIN_4, Level::High);
    let mut cs2 = Output::new(p.PIN_5, Level::High);
    let mut cs3 = Output::new(p.PIN_6, Level::High);
    let mut cs4 = Output::new(p.PIN_7, Level::High);
    let mut spi_cfg = SpiConfig::default();
    spi_cfg.frequency = 1_000_000;
    spi_cfg.phase = Phase::CaptureOnFirstTransition;
    spi_cfg.polarity = Polarity::IdleLow;
    let mut spi = Spi::new_blocking(p.SPI0, clk, din, p.PIN_0, spi_cfg);
    let mut loads = [&mut cs1, &mut cs2, &mut cs3, &mut cs4];

    // Buttons for navigation on cells and confirming placement
    let mut btn_nav = Input::new(p.PIN_8, Pull::Up);
    let mut btn_place = Input::new(p.PIN_9, Pull::Up);

    // Distance sensors triggers (outputs) and echoes (inputs)
    let mut trig1 = Output::new(p.PIN_10, Level::Low);
    let echo1 = Input::new(p.PIN_11, Pull::None);
    let mut trig2 = Output::new(p.PIN_12, Level::Low);
    let echo2 = Input::new(p.PIN_13, Pull::None);
    let mut trig3 = Output::new(p.PIN_14, Level::Low);
    let echo3 = Input::new(p.PIN_15, Pull::None);

    // Buzzer via PWM output for feedback
    let mut pwm_cfg: PwmConfig = Default::default();
    pwm_cfg.top       = 0x9088;
    pwm_cfg.compare_a = pwm_cfg.top / 10 * 9;
    pwm_cfg.enable    = false;
    let mut buzzer = Pwm::new_output_a(p.PWM_SLICE0, p.PIN_16, pwm_cfg.clone());


    // Initialize MAX7219 displays
    for ld in &mut loads {
        init_max7219(&mut spi, *ld);
    }

    clear_all(&mut spi, &mut loads);
    Timer::after(Duration::from_millis(300)).await;
    // Ask user to choose game mode
    let use_sensors = select_mode(&mut spi, &mut loads, &mut btn_nav, &mut btn_place).await;
    beep(&mut buzzer, pwm_cfg.clone(), 80).await;
    clear_all(&mut spi, &mut loads);
    Timer::after(Duration::from_millis(300)).await;
    // initialize the game score
    let mut x_score = 0;
    let mut o_score = 0;

    loop {
        clear_all(&mut spi, &mut loads);
        // check and play what game mode was selected
        // store winner symbol and winning line
        let (winner, win_line) = if use_sensors {
            // play Tic-Tac-Toe with proximity sensors
            play_tic_tac_toe_proximity(
                &mut spi, &mut loads,
                &mut trig1, &echo1,
                &mut trig2, &echo2,
                &mut trig3, &echo3,
                &mut btn_place,
                &mut buzzer,
                pwm_cfg.clone(),
            ).await
        } else {
            // play Tic-Tac-Toe with basic buttons
            play_tic_tac_toe(
                &mut spi, 
                &mut loads, 
                &mut btn_nav, 
                &mut btn_place,
                &mut buzzer,
                pwm_cfg.clone(),
            ).await
        };
        // Update scores
        match winner {
            Some('X') => x_score += 1,
            Some('O') => o_score += 1,
            _ => {}
        }
        // Display the winner screen if there is a winner
        if let (Some(w), Some(line)) = (winner, win_line) {
            display_winner(&mut spi, &mut loads, &mut buzzer, &pwm_cfg, w, line).await;
        }
        // Display the current score
        info!("Score X:{} O:{}", x_score, o_score);
        display_score(&mut spi, &mut loads, x_score, o_score).await;
        Timer::after(Duration::from_secs(5)).await;
        clear_all(&mut spi, &mut loads);
        Timer::after(Duration::from_secs(1)).await;
    }
}

async fn play_tic_tac_toe_proximity<SPI, B2>(
    spi: &mut SPI,
    loads: &mut [&mut Output<'_>; 4],
    trig1: &mut Output<'_>, echo1: &Input<'_>,
    trig2: &mut Output<'_>, echo2: &Input<'_>,
    trig3: &mut Output<'_>, echo3: &Input<'_>,
    btn_place: &mut B2,
    buzzer: &mut Pwm<'_>,
    pwm_cfg: PwmConfig,   
) -> (Option<char>, Option<[usize;3]>)
where
    SPI: embedded_hal_1::spi::SpiBus<u8>,
    B2: embedded_hal_1::digital::InputPin,
{
    // Play Tic-Tac-Toe using proximity sensors
    let mut board = [None; 9];
    let mut current = 'X';
    // for blinking the selected cell
    let mut blink = false;
    let mut last_blink = Instant::now();
    // voting buffer for cell choices
    let mut samples: [Option<usize>; SAMPLE_COUNT] = [None; SAMPLE_COUNT];
    let mut sample_idx = 0;
    // last voted cell choice to display on board
    let mut last_choice: Option<usize> = None;
    // track last button state for edge detection
    let mut place_last = false;

    loop {
        // blinking toggle for highlighting the selected cell
        if Instant::now().duration_since(last_blink) >= Duration::from_millis(300) {
            blink = !blink;
            last_blink = Instant::now();
        }

        //  measure & vote which cell to choose
        let d1 = measure_distance(trig1, echo1).await;
        let d2 = measure_distance(trig2, echo2).await;
        let d3 = measure_distance(trig3, echo3).await;
        if let (Some(d1), Some(d2), Some(d3)) = (d1, d2, d3) {
            if let Some(raw) = choose_cell(d1, d2, d3) {
                // store the cell votes in the samples buffer
                samples[sample_idx] = Some(raw);
                sample_idx = (sample_idx + 1) % SAMPLE_COUNT;
            }
        }

        // count how many times each cell was voted to be chosen
        let mut counts = [0usize; 9];
        for &s in samples.iter().flatten() {
            counts[s] += 1;
        }
        let (best_cell, best_votes) = counts
            .iter()
            .enumerate()
            .fold((None, 0), |(bidx, bv), (idx, &c)| {
                if c > bv { (Some(idx), c) } else { (bidx, bv) }
            });
        // if a cell was voted enough times, it becomes the choice
        let voted = if best_votes >= SAMPLE_MIN { best_cell } else { None };

        //  only accept the cell choice if the spot is free
        let new_choice = if let Some(idx) = voted {
            if board[idx].is_none() {
                Some(idx)
            } else {
                None
            }
        } else {
            None
        };

        // update what to highlight
        if new_choice != last_choice {
            last_choice = new_choice;
            blink = true;
        }

        // draw the updated board and highlight the choice
        let mut fb = [0u8; 64];
        draw_board_fb(&mut fb, &board);
        if blink {
            if let Some(idx) = last_choice {
                // draw the current symbol in the chosen cell
                draw_symbol_fb(&mut fb, idx, current);
            }
        }
        // push the framebuffer to the matrix displays to show the board
        push_fb(spi, loads, &fb);

        // place‑button to confirm the choice and place the symbol on board
        let place_now = btn_place.is_low().unwrap_or(false);
        if place_now && !place_last {
            if let Some(idx) = last_choice {
                board[idx] = Some(current);
                // beep on placement
                beep(buzzer, pwm_cfg.clone(), 80).await;
                // check for a winner or a draw
                if let Some((w,line)) = check_winner_line(&board) {
                    // if there is a winner, return it and the winning line
                    return (Some(w), Some(line));
                }
                if board.iter().all(|&c| c.is_some()) { return (None,None); }
                // prepare for the next turn
                current = if current == 'X' { 'O' } else { 'X' };
            }
            // clear votes + cursor
            samples.iter_mut().for_each(|s| *s = None);
            last_choice = None;
            blink = true;
        }
        place_last = place_now;
        Timer::after(Duration::from_millis(150)).await;
    }
}

async fn play_tic_tac_toe<SPI,B1,B2>(
    spi:&mut SPI, loads:&mut [&mut Output<'_>;4],
    btn_nav:&mut B1, btn_place:&mut B2,
    buzzer: &mut Pwm<'_>,
    pwm_cfg: PwmConfig,  
)->(Option<char>,Option<[usize;3]>)
where
    SPI: embedded_hal_1::spi::SpiBus<u8>,
    B1: embedded_hal_1::digital::InputPin,
    B2: embedded_hal_1::digital::InputPin,
{
    // Play Tic-Tac-Toe using basic buttons one for navigation and one for placement
    let mut board = [None; 9];
    let mut cursor = 0;
    let mut current = 'X';
    let mut blink = false;

    // track last button states for edge detection
    let mut nav_last = false;
    let mut place_last = false;
    // track blink timing separately
    let mut last_blink = Instant::now();

    loop {
        // handle blink timing (300ms)
        if Instant::now().duration_since(last_blink) >= Duration::from_millis(300) {
            blink = !blink;
            last_blink = Instant::now();
        }

        // build framebuffer once per loop
        let mut fb = [0u8; 64];
        draw_board_fb(&mut fb, &board);
        if blink {
            draw_symbol_fb(&mut fb, cursor, current);
        }
        // push to display
        push_fb(spi, loads, &fb);

        // poll buttons every 100ms
        let nav_now = btn_nav.is_low().unwrap_or(false);
        let place_now = btn_place.is_low().unwrap_or(false);

        // navigation edge
        if nav_now && !nav_last {
            cursor = next_free(&board, cursor);
            blink = true;
        }
        // place edge
        if place_now && !place_last {
            if board[cursor].is_none() {
                board[cursor] = Some(current);
                 // beep on placement
                beep(buzzer, pwm_cfg.clone(), 80).await;
                // check for a winner or a draw
                // if there is a winner, return it and the winning line
                if let Some((w,line))=check_winner_line(&board) { 
                    return (Some(w),Some(line)); 
                }
                if board.iter().all(|&c| c.is_some()) {
                    return (None,None);
                }
                // set the next cursor on the next free cell
                // and switch the current player
                cursor = next_free(&board, cursor);
                current = if current == 'X' { 'O' } else { 'X' };
                blink = true;
            }
        }
        nav_last = nav_now;
        place_last = place_now;

        // wait debounce interval
        Timer::after(Duration::from_millis(100)).await;
    }
}

async fn select_mode<SPI, B1, B2>(
    spi: &mut SPI,
    loads: &mut [&mut Output<'_>; 4],
    btn_basic: &mut B1,
    btn_sensors: &mut B2,
) -> bool
where
    SPI: embedded_hal_1::spi::SpiBus<u8>,
    B1: embedded_hal_1::digital::InputPin,
    B2: embedded_hal_1::digital::InputPin,
{
    // Scrolls the SELECT_TEXT at the beginning and returns `true` if the blue button
    // (play with sensors) was pressed, or `false` if the red button (playh basic) was pressed.
    // the text is made of 3×5 characters
    // prepare off-screen buffer
    let mut off_fb = [false; OFF_WIDTH * OFF_HEIGHT];
    for (i, ch) in START_TEXT.chars().enumerate() {
        // fill the off-screen framebuffer with the characters
        let pat = char_pattern(ch);
        for y in 0..OFF_HEIGHT {
            for x in 0..3 {
                if (pat[y] >> (2 - x)) & 1 != 0 {
                    off_fb[y * OFF_WIDTH + (i * 4 + x)] = true;
                }
            }
        }
    }
    let mut xoff: isize = -16;
    loop {
        // build window framebuffer
        let mut fb = [0u8; 64];
        for y in 0..OFF_HEIGHT {
            for x in 0..16 {
                let src = xoff + x as isize;
                if src >= 0 && (src as usize) < OFF_WIDTH && off_fb[y * OFF_WIDTH + src as usize] {
                    // set pixel for the character in framebuffer
                    set_fb_pixel(&mut fb, y + 5, x);
                }
            }
        }
        push_fb(spi, loads, &fb);
        // check buttons
        if btn_basic.is_low().unwrap_or(false) {
            Timer::after(Duration::from_millis(300)).await;
            return false;
        }
        if btn_sensors.is_low().unwrap_or(false) {
            Timer::after(Duration::from_millis(300)).await;
            return true;
        }
        // scroll the text
        xoff += 1;
        if xoff > OFF_WIDTH as isize { xoff = -16; }
        Timer::after(Duration::from_millis(100)).await;
    }
}

fn choose_cell(dist1: u32, dist2: u32, dist3: u32) -> Option<usize> {
    // function for choosing a cell based on three sensor distances
    // using inverted rows for sensor 1 & 2, and normal rows for sensor 3

    let abs_diff = |a, b| if a > b { a - b } else { b - a };

    // 1) if sensor 1 & 2 roughly agree but sensor 3 differs -> pick sensor 3
    // the sensors are too close to each other and when choosing middle column,
    // all 3 measures a distance and its not good.
    if abs_diff(dist1, dist2) <= APPROX_MARGIN
        && abs_diff(dist3, dist1) > APPROX_MARGIN
    {
        // map sensor 3 normally: closest -> row 0, then 1, then 2
        let r3 = if dist3 < ROW_0_S3_MAX && dist3 >= ROW_0_S3_MIN {
            0
        } else if dist3 < ROW_1_S3_MAX && dist3 >= ROW_1_S3_MIN {
            1
        } else if dist3 < ROW_2_S3_MAX && dist3 >= ROW_2_S3_MIN {
            2
        } else {
            // sensor 3 is out of range, so we cannot pick a cell
            return None;
        };
        // return the index of the cell based on sensor 3
        return Some(r3 * 3 + 1);
    }

    // 2) otherwise map each sensor individually
    // sensor 1 -> col 2, inverted: closest -> row 2, mid->1, far->0
    let r1 = if dist1 < ROW_2_MAX && dist1 >= ROW_2_MIN {
        Some(2)
    } else if dist1 < ROW_1_MAX && dist1 >= ROW_1_MIN {
        Some(1)
    } else if dist1 < ROW_0_MAX && dist1 >= ROW_0_MIN {
        Some(0)
    } else {
        // sensor 1 is out of range, so we cannot pick a cell
        None
    };
    // sensor 2 -> col 0, inverted
    let r2 = if dist2 < ROW_2_MAX && dist2 >= ROW_2_MIN {
        Some(2)
    } else if dist2 < ROW_1_MAX && dist2 >= ROW_1_MIN {
        Some(1)
    } else if dist2 < ROW_0_MAX && dist2 >= ROW_0_MIN {
        Some(0)
    } else {
        None
    };
    // sensor 3 -> col 1, normal
    let r3 = if dist3 < ROW_0_S3_MAX && dist3 >= ROW_0_S3_MIN {
        Some(0)
    } else if dist3 < ROW_1_S3_MAX && dist3 >= ROW_1_S3_MIN {
        Some(1)
    } else if dist3 < ROW_2_S3_MAX && dist3 >= ROW_2_S3_MIN {
        Some(2)
    } else {
        None
    };

    // pick exactly one sensor
    // if more than one sensor is valid, return None
    let mut choice = None;
    let mut seen = 0;
    if let Some(row) = r1 {
        choice = Some((row, 2)); seen += 1;
    }
    if let Some(row) = r2 {
        if seen > 0 { return None; }
        choice = Some((row, 0)); seen += 1;
    }
    if let Some(row) = r3 {
        if seen > 0 { return None; }
        choice = Some((row, 1));
    }
    // compute board index
    choice.map(|(r, c)| r * 3 + c)
}

async fn measure_distance(trig: &mut Output<'_>, echo: &Input<'_>) -> Option<u32> {
    // function to measure distance in cm using HC-SR04 ultrasonic sensor
    // Send 10us pulse
    trig.set_low();
    Timer::after_micros(2).await;
    trig.set_high();
    Timer::after_micros(10).await;
    trig.set_low();

    // Wait for echo to go high
    let start = Instant::now();
    while !echo.is_high() {
        if Instant::now().duration_since(start).as_micros() > 100_000 {
            // Timeout if echo does not go high
            return None;
        }
    }
    // Record the time when echo went high
    let echo_start = Instant::now();

    // Wait for echo to go low
    while echo.is_high() {
        if Instant::now().duration_since(echo_start).as_micros() > 100_000 {
            // Timeout if echo does not go low
            return None;
        }
    }
    // Calculate the duration of the echo pulse
    let duration = Instant::now().duration_since(echo_start).as_micros();

    // Sound speed: 343 m/s = 0.0343 cm/us
    // Distance = (duration / 2) * 0.0343
    // Return the distance in centimeters
    let distance_cm = (duration / 2) as u32 * 343 / 10_000;
    Some(distance_cm)
}

fn next_free(board: &[Option<char>; 9], start: usize) -> usize {
    // find the next free cell in the board starting from `start`
    (1..=9)
        .map(|i| (start + i) % 9)
        .find(|&i| board[i].is_none())
        .unwrap_or(start)
}

async fn display_winner<SPI>(
    spi: &mut SPI,
    loads: &mut [&mut Output<'_>; 4],
    buzzer: &mut Pwm<'_>,
    base_cfg: &PwmConfig,
    winner: char,
    win_line: [usize;3]
) where SPI: embedded_hal_1::spi::SpiBus<u8> {
    // Display the winner screen with the winning line and a message
    let mut fb = [0u8;64];
    // draw the winning symbols
    for &idx in &win_line {
        draw_symbol_fb(&mut fb, idx, winner);
    }
    // overlay the win-line
    draw_win_line(&mut fb, win_line);
    push_fb(spi, loads, &fb);
    Timer::after(Duration::from_millis(300)).await;
    // play a sound effect for the winning line
    play_line_effect(buzzer, base_cfg).await;
    Timer::after(Duration::from_secs(1)).await;

    // display the "X/O WON" message
    clear_all(spi, loads);
    let mut fb2 = [0u8;64];
    draw_symbol_fb(&mut fb2, 1, winner);
    let won = ['W','O','N'];
    for (i,&c) in won.iter().enumerate() {
        // draw each character of "WON" after the winner symbol
        draw_char_fb(&mut fb2, 8, 2+i*4, c);
    }
    push_fb(spi, loads, &fb2);
    // play a melody for the win screen
    play_melody(buzzer, base_cfg).await;
}

fn check_winner_line(board: &[Option<char>;9]) -> Option<(char,[usize;3])> {
    // Check the board for a winner and return the winning character and line indices
    const LINES: [[usize;3];8] = [
        [0,1,2],[3,4,5],[6,7,8],
        [0,3,6],[1,4,7],[2,5,8],
        [0,4,8],[2,4,6],
    ];
    for ln in LINES {
        if let (Some(a),Some(b),Some(c)) = (board[ln[0]],board[ln[1]],board[ln[2]]) {
            if a==b && b==c { return Some((a,ln)); }
        }
    }
    None
}

fn draw_win_line(fb: &mut [u8; 64], line: [usize; 3]) {
    // After a win is detected, draws a line overlay across the winning cells
    let start_idx = line[0];
    let end_idx = line[2];
    // calculate the start and end row/col for the line
    let sr = (start_idx / 3) * 5 + 3;
    let sc = (start_idx % 3) * 5 + 3;
    let er = (end_idx / 3) * 5 + 3;
    let ec = (end_idx % 3) * 5 + 3;
    // draw the line between the start and end points
    let dr = (er as isize - sr as isize).abs();
    let dc = (ec as isize - sc as isize).abs();
    let steps = dr.max(dc);
    // Bresenham's line algorithm to draw the line
    for i in 0..=steps {
        let y = (sr as isize * (steps - i) + er as isize * i) / steps;
        let x = (sc as isize * (steps - i) + ec as isize * i) / steps;
        if y >= 0 && x >= 0 && y < 16 && x < 16 {
            // set the pixel in the framebuffer
            set_fb_pixel(fb, y as usize, x as usize);
        }
    }
}

async fn display_score<SPI>(
    spi: &mut SPI,
    loads: &mut [&mut Output<'_>; 4],
    x_score: usize,
    o_score: usize,
) where SPI: embedded_hal_1::spi::SpiBus<u8> {
    // Display the current score on the matrix displays
    let mut fb = [0u8; 64];
    // draw game-style X, then ": ", then score
    // check if the score is more than 9, then draw two digits
    draw_symbol_fb(&mut fb, 0, 'X');
    set_fb_pixel(&mut fb, 2, 6);
    set_fb_pixel(&mut fb, 3, 6);
    if x_score > 9 {
        draw_digit_fb(&mut fb, 0, 8, x_score / 10);
        draw_digit_fb(&mut fb, 0, 12, x_score % 10);
    } else {
        draw_digit_fb(&mut fb, 0, 8, x_score);
    }
    // draw game-style O, then ": ", then score\
    // check if the score is more than 9, then draw two digits
    draw_symbol_fb(&mut fb, 6, 'O');
    set_fb_pixel(&mut fb, 12, 6);
    set_fb_pixel(&mut fb, 13, 6);
    if o_score > 9  {
        draw_digit_fb(&mut fb, 10, 8, o_score / 10);
        draw_digit_fb(&mut fb, 10, 12, o_score % 10);
    } else {
        draw_digit_fb(&mut fb, 10, 8, o_score);
    }
    push_fb(spi, loads, &fb);
}

fn freq_to_top(freq_hz: u32) -> u16 {
    // Convert a desired frequency into a PWM top value
    const SYS_CLK_HZ: u32 = 125_000_000;
    let top = (SYS_CLK_HZ / freq_hz) - 1;
    top.min(u16::MAX as u32) as u16
}

async fn play_melody(buzzer: &mut Pwm<'_>, base_cfg: &PwmConfig) {
    // Play a victory melody with brief silences between notes.
    // "Ode to Joy" fragment
    let melody: &[(u32, u64)] = &[
        (330, 150), (330, 150),
        (349, 300),             
        (392, 300),            
        (392, 300),
        (349, 300), 
        (330, 300),       
        (294, 300),      
        (262, 150), (262, 150), 
        (294, 300),          
        (330, 300),   
        (330, 300),            
        (294, 600), 
    ];

    let mut silence_cfg = base_cfg.clone();
    silence_cfg.enable = false;

    for &(freq, dur) in melody {
        // note on
        let mut note_cfg = base_cfg.clone();
        note_cfg.top       = freq_to_top(freq);
        note_cfg.compare_a = note_cfg.top / 4;
        note_cfg.enable    = true;
        buzzer.set_config(&note_cfg);
        Timer::after(Duration::from_millis(dur)).await;

        // brief silence
        buzzer.set_config(&silence_cfg);
        Timer::after(Duration::from_millis(50)).await;
    }

    // ensure off at end
    buzzer.set_config(&silence_cfg);
}

async fn play_line_effect(buzzer: &mut Pwm<'_>, base_cfg: &PwmConfig) {
    // Play an  effect for displaying a winning line.
    const STEPS: usize    = 8;
    const START_HZ: u32   = 1200;
    const END_HZ: u32     = 400;
    const TOTAL_MS: u64   = 500;
    const STEP_MS: u64    = TOTAL_MS / STEPS as u64;

    // Precompute each pitch
    let freqs: [u32; STEPS] = {
        let mut a = [0; STEPS];
        for i in 0..STEPS {
            // linearly interpolate from START_HZ down to END_HZ
            let f = START_HZ - ((START_HZ - END_HZ) * i as u32 / (STEPS - 1) as u32);
            a[i] = f;
        }
        a
    };

    // Play each one for STEP_MS milliseconds
    for &hz in &freqs {
        let mut cfg = base_cfg.clone();
        cfg.top       = freq_to_top(hz);
        cfg.compare_a = cfg.top / 2;
        cfg.enable    = true;
        buzzer.set_config(&cfg);
        Timer::after(Duration::from_millis(STEP_MS)).await;
    }

    // fade out: quick ramp to silence over 100ms
    let mut off = base_cfg.clone();
    off.enable = false;
    buzzer.set_config(&off);
    Timer::after(Duration::from_millis(100)).await;
}

async fn beep(buzzer: &mut Pwm<'_>, base_cfg: PwmConfig, dur_ms: u64) {
    // Play a short beep for button press feedback
    // turn it on
    let mut on = base_cfg.clone();
    on.enable = true;
    buzzer.set_config(&on);
    Timer::after(Duration::from_millis(dur_ms)).await;
    // turn it off
    let mut off = on;
    off.enable = false;
    buzzer.set_config(&off);
}

fn send_command<SPI: embedded_hal_1::spi::SpiBus<u8>>(
    spi: &mut SPI,
    load: &mut Output<'_>,
    reg: u8,
    data: u8,
) {
    // function to send a command to the MAX7219 to set a register
    load.set_low();
    let _ = spi.write(&[reg, data]);
    load.set_high();
}

fn init_max7219<SPI: embedded_hal_1::spi::SpiBus<u8>>(spi: &mut SPI, load: &mut Output<'_>) {
    // Initialize the MAX7219 display by sending the necessary commands
    send_command(spi, load, REG_SHUTDOWN, 0x01);
    send_command(spi, load, REG_SCAN_LIMIT, 0x07);
    send_command(spi, load, REG_DECODE_MODE, 0x00);
    send_command(spi, load, REG_DISPLAY_TEST, 0x00);
    send_command(spi, load, REG_INTENSITY, 0x00);
    // Clear all registers
    for i in 1..=8 {
        send_command(spi, load, i, 0x00);
    }
}

fn matrix_coords(row: usize, col: usize) -> (usize, usize, usize, bool) {
    // Convert the row and column coordinates to matrix coordinates
    // based on the specific layout of the project
    // 2 matrix are inverted, 2 are normal
    match (row, col) {
        (0..=7, 0..=7) => (0, row, col, false),
        (0..=7, 8..=15) => (1, row, col - 8, true),
        (8..=15, 0..=7) => (2, row - 8, col, false),
        (8..=15, 8..=15) => (3, row - 8, col - 8, true),
        _ => defmt::panic!("Invalid coords {} {}", row, col),
    }
}

fn clear_all<SPI: embedded_hal_1::spi::SpiBus<u8>>(spi: &mut SPI, loads: &mut [&mut Output<'_>; 4]) {
    // clear the display by sending 0 to all registers
    for _ in 0..2 {
        for row in 1..=8 {
            for ld in loads.iter_mut() {
                send_command(spi, *ld, row as u8, 0);
            }
        }
    }
}

fn set_fb_pixel(fb: &mut [u8; 64], row: usize, col: usize) {
    // Set a pixel in the framebuffer at (row, col) in the 16x16 matrix
    if row > 15 || col > 15 { return; }
    let (m, lr, lc, flip) = matrix_coords(row, col);
    let (rr, cc) = if flip { (7 - lr, 7 - lc) } else { (lr, lc) };
    fb[m * 8 + rr] |= 1 << (7 - cc);
}

fn draw_char_fb(fb: &mut [u8; 64], row: usize, col: usize, c: char) {
    // Draw a single character (3×5) at (row,col) for displaying the winner
    let pat = char_pattern(c);
    for y in 0..OFF_HEIGHT {
        for x in 0..3 {
            if (pat[y] >> (2 - x)) & 1 != 0 {
                set_fb_pixel(fb, row + y, col + x);
            }
        }
    }
}

fn draw_digit_fb(fb: &mut [u8; 64], row: usize, col: usize, num: usize) {
    // Draw a single digit (0-9) at (row,col) for displaying the score
    let ch = if num < 10 { (b'0' + num as u8) as char } else { '?'};
    draw_char_fb(fb, row, col, ch);
}

fn draw_board_fb(fb: &mut [u8; 64], board: &[Option<char>; 9]) {
    // Draw the Tic-Tac-Toe board in the framebuffer
    for (i, &c) in board.iter().enumerate() {
        if let Some(sym) = c {
            draw_symbol_fb(fb, i, sym);
        }
    }
}

fn draw_symbol_fb(fb: &mut [u8; 64], idx: usize, symbol: char) {
    // Draw a symbol (X or O) in the specified cell of the framebuffer
    // X and O is drawn in a 4x4 grid in the cell
    let r = idx / 3;
    let c = idx % 3;
    let sr = r * 5 + 1;
    let sc = c * 5 + 1;
    let pattern = if symbol == 'X' {
        [0b1001, 0b0110, 0b0110, 0b1001]
    } else {
        [0b0110, 0b1001, 0b1001, 0b0110]
    };
    for (dy, &row_bits) in pattern.iter().enumerate() {
        for dx in 0..4 {
            if (row_bits >> (3 - dx)) & 1 != 0 {
                let row = sr + dy;
                let col = sc + dx;
                set_fb_pixel(fb, row, col);
            }
        }
    }
}

fn push_fb<SPI: embedded_hal_1::spi::SpiBus<u8>>(
    spi: &mut SPI,
    loads: &mut [&mut Output<'_>],
    fb: &[u8; 64],
) {
    // Push the framebuffer to the MAX7219 displays to show the content
    for row in 0..16 {
        for m in 0..4 {
            let data = fb[m * 8 + (row % 8)];
            send_command(spi, loads[m], (row % 8 + 1) as u8, data);
        }
    }
}

fn char_pattern(c: char) -> [u8; OFF_HEIGHT] {
    // 3×5 row-based font patterns: each entry is 5 rows of 3-bit data
    match c {
        'A'=>[0b010,0b101,0b111,0b101,0b101],
        'B'=>[0b110,0b101,0b110,0b101,0b110],
        'C'=>[0b011,0b100,0b100,0b100,0b011],
        'D'=>[0b110,0b101,0b101,0b101,0b110],
        'E'=>[0b111,0b100,0b110,0b100,0b111],
        'G'=>[0b011,0b100,0b101,0b101,0b011],
        'H'=>[0b101,0b101,0b111,0b101,0b101],
        'I'=>[0b111,0b010,0b010,0b010,0b111],
        'L'=>[0b100,0b100,0b100,0b100,0b111],
        'M'=>[0b101,0b111,0b111,0b101,0b101],
        'N'=>[0b101,0b111,0b101,0b101,0b101],
        'O'=>[0b111,0b101,0b101,0b101,0b111],
        'P'=>[0b110,0b101,0b110,0b100,0b100],
        'R'=>[0b110,0b101,0b110,0b101,0b101],
        'S'=>[0b011,0b100,0b010,0b001,0b110],
        'T'=>[0b111,0b010,0b010,0b010,0b010],
        'U'=>[0b101,0b101,0b101,0b101,0b111],
        'W'=>[0b101,0b101,0b101,0b111,0b101],
        'X'=>[0b101,0b010,0b010,0b010,0b101],
        'Y'=>[0b101,0b101,0b010,0b010,0b010],
        '0'=>[0b111,0b101,0b101,0b101,0b111],
        '1'=>[0b010,0b110,0b010,0b010,0b111],
        '2'=>[0b111,0b001,0b111,0b100,0b111],
        '3'=>[0b111,0b001,0b011,0b001,0b111],
        '4'=>[0b101,0b101,0b111,0b001,0b001],
        '5'=>[0b111,0b100,0b111,0b001,0b111],
        '6'=>[0b111,0b100,0b111,0b101,0b111],
        '7'=>[0b111,0b001,0b010,0b100,0b100],
        '8'=>[0b111,0b101,0b111,0b101,0b111],
        '9'=>[0b111,0b101,0b111,0b001,0b111],
        '='=>[0b000,0b111,0b000,0b111,0b000],
        ' '=>[0b000,0b000,0b000,0b000,0b000],
        _  =>[0b000,0b000,0b000,0b000,0b000],
    }
}