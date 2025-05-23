#![no_std]
#![no_main]

use defmt::*;
use embassy_executor::Spawner;
use embassy_rp::peripherals::SPI0;
use embassy_rp::spi::{Blocking, Config as SpiConfig, Spi, Phase, Polarity};
use embassy_time::{Timer, Duration, Instant};
use embassy_rp::gpio::{Level, Output, Input, Pull};
use {defmt_rtt as _, panic_probe as _};

// MAX7219 register addresses
const REG_NOOP: u8 = 0x00;
const REG_DIGIT0: u8 = 0x01;
const REG_DIGIT1: u8 = 0x02;
const REG_DIGIT2: u8 = 0x03;
const REG_DIGIT3: u8 = 0x04;
const REG_DIGIT4: u8 = 0x05;
const REG_DIGIT5: u8 = 0x06;
const REG_DIGIT6: u8 = 0x07;
const REG_DIGIT7: u8 = 0x08;
const REG_DECODE_MODE: u8 = 0x09;
const REG_INTENSITY: u8 = 0x0A;
const REG_SCAN_LIMIT: u8 = 0x0B;
const REG_SHUTDOWN: u8 = 0x0C;
const REG_DISPLAY_TEST: u8 = 0x0F;

#[embassy_executor::main]
async fn main(_spawner: Spawner) {
    info!("Tic-Tac-Toe starting...");
    let p = embassy_rp::init(Default::default());

    // SPI & CS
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

    // Buttons
    let mut btn_nav = Input::new(p.PIN_8, Pull::Up);
    let mut btn_place = Input::new(p.PIN_9, Pull::Up);

    // Init displays
    for ld in &mut loads {
        init_max7219(&mut spi, *ld);
    }

    let mut x_score = 0;
    let mut o_score = 0;

    loop {
        clear_all(&mut spi, &mut loads);
        let winner = play_tic_tac_toe(&mut spi, &mut loads, &mut btn_nav, &mut btn_place).await;
        match winner {
            Some('X') => x_score += 1,
            Some('O') => o_score += 1,
            _ => {}
        }
        info!("Score X:{} O:{}", x_score, o_score);
        clear_all(&mut spi, &mut loads);
        Timer::after(Duration::from_secs(2)).await;
    }
}

async fn play_tic_tac_toe<SPI, B1, B2>(
    spi: &mut SPI,
    loads: &mut [&mut Output<'_>; 4],
    btn_nav: &mut B1,
    btn_place: &mut B2,
) -> Option<char>
where
    SPI: embedded_hal_1::spi::SpiBus<u8>,
    B1: embedded_hal_1::digital::InputPin,
    B2: embedded_hal_1::digital::InputPin,
{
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
        for row in 0..16 {
            for m in 0..4 {
                let data = fb[m*8 + row % 8];
                send_command(spi, loads[m], (row % 8 + 1) as u8, data);
            }
        }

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
                if let Some(w) = check_winner(&board) {
                    return Some(w);
                }
                if board.iter().all(|&c| c.is_some()) {
                    return None;
                }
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

fn next_free(board: &[Option<char>; 9], start: usize) -> usize {
    (1..=9)
        .map(|i| (start + i) % 9)
        .find(|&i| board[i].is_none())
        .unwrap_or(start)
}

fn draw_board_fb(fb: &mut [u8; 64], board: &[Option<char>; 9]) {
    for (i, &c) in board.iter().enumerate() {
        if let Some(sym) = c {
            draw_symbol_fb(fb, i, sym);
        }
    }
}

fn draw_symbol_fb(fb: &mut [u8; 64], idx: usize, symbol: char) {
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
                let (m, lr, lc, flip) = matrix_coords(row, col);
                let (rr, cc) = if flip { (7 - lr, 7 - lc) } else { (lr, lc) };
                fb[m*8 + rr] |= 1 << (7 - cc);
            }
        }
    }
}

fn matrix_coords(row: usize, col: usize) -> (usize, usize, usize, bool) {
    match (row, col) {
        (0..=7, 0..=7) => (0, row, col, false),
        (0..=7, 8..=15) => (1, row, col - 8, true),
        (8..=15, 0..=7) => (2, row - 8, col, false),
        (8..=15, 8..=15) => (3, row - 8, col - 8, true),
        _ => defmt::panic!("Invalid coords {} {}", row, col),
    }
}

fn check_winner(board: &[Option<char>; 9]) -> Option<char> {
    const LINES: [[usize; 3]; 8] = [
        [0, 1, 2], [3, 4, 5], [6, 7, 8],
        [0, 3, 6], [1, 4, 7], [2, 5, 8],
        [0, 4, 8], [2, 4, 6],
    ];
    for &ln in &LINES {
        if let (Some(a), Some(b), Some(c)) = (board[ln[0]], board[ln[1]], board[ln[2]]) {
            if a == b && b == c {
                return Some(a);
            }
        }
    }
    None
}

fn clear_all<SPI: embedded_hal_1::spi::SpiBus<u8>>(spi: &mut SPI, loads: &mut [&mut Output<'_>; 4]) {
    for _ in 0..2 {
        for row in 1..=8 {
            for ld in loads.iter_mut() {
                send_command(spi, *ld, row as u8, 0);
            }
        }
    }
}

fn send_command<SPI: embedded_hal_1::spi::SpiBus<u8>>(
    spi: &mut SPI,
    load: &mut Output<'_>,
    reg: u8,
    data: u8,
) {
    load.set_low();
    let _ = spi.write(&[reg, data]);
    load.set_high();
}

fn init_max7219<SPI: embedded_hal_1::spi::SpiBus<u8>>(spi: &mut SPI, load: &mut Output<'_>) {
    send_command(spi, load, REG_SHUTDOWN, 0x01);
    send_command(spi, load, REG_SCAN_LIMIT, 0x07);
    send_command(spi, load, REG_DECODE_MODE, 0x00);
    send_command(spi, load, REG_DISPLAY_TEST, 0x00);
    send_command(spi, load, REG_INTENSITY, 0x00);
    for i in 1..=8 {
        send_command(spi, load, i, 0x00);
    }
}