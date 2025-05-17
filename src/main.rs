#![no_std]
#![no_main]

use defmt::*;
use embassy_executor::Spawner;
use embassy_rp::peripherals::SPI0;
use embassy_rp::spi::{Blocking, Config as SpiConfig, Spi, Phase, Polarity};
use embassy_time::{Timer, Duration, Instant};
use embassy_rp::gpio::{Level, Output, Pin, Input, Pull};
use embassy_rp::pwm::{Pwm, Config as PwmConfig};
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

// Matrix pattern: smiley face
const MATRIX: [u8; 8] = [
    0b00000000, // Row 1
    0b00000000, // Row 2
    0b00000000, // Row 3
    0b11111111, // Row 4 <- Only this row is ON (full row)
    0b00000000, // Row 5
    0b00000000, // Row 6
    0b00000000, // Row 7
    0b00000000, // Row 8
];

// Letter K
const LETTER_K: [u8; 8] = [
    0b00000000,
    0b00000001,
    0b10000010,
    0b01000100,
    0b00101000,
    0b00010000,
    0b00010000,
    0b11111111,
];


// Letter A
const LETTER_A: [u8; 8] = [
    0b00000000,
    0b01111111,
    0b10001000,
    0b10001000,
    0b10001000,
    0b10001000,
    0b01111111,
    0b00000000,
];

// Letter R
const LETTER_R: [u8; 8] = [
    0b00000000,
    0b0000000,
    0b11110001,
    0b10001010,
    0b10001100,
    0b10001000,
    0b10001000,
    0b11111111,
];

const LETTER_D: [u8; 8] = [
    0b00000000,
    0b00000000,
    0b00000000,
    0b00001100,
    0b00010010,
    0b00100001,
    0b01000001,
    0b11111111,
];

const LETTER_N: [u8; 8] = [
    0b11111111,
    0b00000010,
    0b00000100,
    0b00001000,
    0b00010000,
    0b00100000,
    0b01000000,
    0b11111111,
];

const LETTER_I: [u8; 8] = [
    0b00000000,
    0b01111110,
    0b00011000,
    0b00011000,
    0b00011000,
    0b00011000,
    0b01111110,
    0b00000000,
];

const HEART: [u8; 8] = [
    0b00000000,
    0b01100110,
    0b11111111,
    0b11111111,
    0b11111111,
    0b01111110,
    0b00111100,
    0b00011000,
];

const LETTER_P: [u8; 8] = [
    0b00000000,
    0b11111110,
    0b10000010,
    0b10000010,
    0b11111110,
    0b10000000,
    0b10000000,
    0b10000000,
];

const LETTER_M: [u8; 8] = [
    0b00000000,
    0b10000001,
    0b11000011,
    0b10100101,
    0b10011001,
    0b10000001,
    0b10000001,
    0b10000001,
];

#[embassy_executor::main]
async fn main(_spawner: Spawner) {
    info!("MAX7219 LED matrix demo starting...");

    let p = embassy_rp::init(Default::default());

    let sck = p.PIN_2;   // CLK
    let mosi = p.PIN_3;  // DIN
    let cs1 = p.PIN_4;    // LOAD/CS
    let cs2 = p.PIN_5;    // LOAD/CS
    let cs3 = p.PIN_6;    // LOAD/CS
    let cs4 = p.PIN_7;    // LOAD/CS

    let button_red = Input::new(p.PIN_8, Pull::Up);
    let button_blue = Input::new(p.PIN_9, Pull::Up);

    // Buzzer on PWM Slice 0, Channel A, PIN 16
    let mut buzzer = Output::new(p.PIN_16, Level::Low);

    let mut load1 = Output::new(cs1, Level::High);
    let mut load2 = Output::new(cs2, Level::High);
    let mut load3 = Output::new(cs3, Level::High);
    let mut load4 = Output::new(cs4, Level::High);
    let mut trig = Output::new(p.PIN_10, Level::Low);
    let echo = Input::new(p.PIN_11, Pull::None);
    let mut trig2 = Output::new(p.PIN_12, Level::Low);
    let echo2 = Input::new(p.PIN_13, Pull::None);
    let mut trig3 = Output::new(p.PIN_14, Level::Low);
    let echo3 = Input::new(p.PIN_15, Pull::None);


    // Configure SPI
    let mut spi_config = SpiConfig::default();
    // set the SPI frequency to 1 MHz
    spi_config.frequency = 1_000_000;
    spi_config.phase = Phase::CaptureOnFirstTransition;
    spi_config.polarity = Polarity::IdleLow;
    let mut spi = Spi::new_blocking(p.SPI0, sck, mosi, p.PIN_0, spi_config);

    // Initialize MAX7219
    send_command(&mut spi, &mut load1, REG_SHUTDOWN, 0x01);    // Normal operation
    send_command(&mut spi, &mut load1, REG_SCAN_LIMIT, 0x07); // Scan all digits
    send_command(&mut spi, &mut load1, REG_DECODE_MODE, 0x00); // No decode
    send_command(&mut spi, &mut load1, REG_SHUTDOWN, 0x01);    // Normal operation
    send_command(&mut spi, &mut load1, REG_DISPLAY_TEST, 0x00); // No test
    send_command(&mut spi, &mut load1, REG_INTENSITY, 0x01);   // Medium intensity

    for i in 1..=8 {
        send_command(&mut spi, &mut load1, i, 0x00);
    }

    // Initialize MAX7219
    send_command(&mut spi, &mut load2, REG_SCAN_LIMIT, 0x07); // Scan all digits
    send_command(&mut spi, &mut load2, REG_DECODE_MODE, 0x00); // No decode
    send_command(&mut spi, &mut load2, REG_SHUTDOWN, 0x01);    // Normal operation
    send_command(&mut spi, &mut load2, REG_DISPLAY_TEST, 0x00); // No test
    send_command(&mut spi, &mut load2, REG_INTENSITY, 0x01);   // Medium intensity

    for i in 1..=8 {
        send_command(&mut spi, &mut load2, i, 0x00);
    }

    // Initialize MAX7219
    send_command(&mut spi, &mut load3, REG_SHUTDOWN, 0x01);    // Normal operation
    send_command(&mut spi, &mut load3, REG_SCAN_LIMIT, 0x07); // Scan all digits
    send_command(&mut spi, &mut load3, REG_DECODE_MODE, 0x00); // No decode
    send_command(&mut spi, &mut load3, REG_SHUTDOWN, 0x01);    // Normal operation
    send_command(&mut spi, &mut load3, REG_DISPLAY_TEST, 0x00); // No test
    send_command(&mut spi, &mut load3, REG_INTENSITY, 0x01);   // Medium intensity

    for i in 1..=8 {
        send_command(&mut spi, &mut load3, i, 0x00);
    }

    // Initialize MAX7219
    send_command(&mut spi, &mut load4, REG_SHUTDOWN, 0x01);    // Normal operation
    send_command(&mut spi, &mut load4, REG_SCAN_LIMIT, 0x07); // Scan all digits
    send_command(&mut spi, &mut load4, REG_DECODE_MODE, 0x00); // No decode
    send_command(&mut spi, &mut load4, REG_SHUTDOWN, 0x01);    // Normal operation
    send_command(&mut spi, &mut load4, REG_DISPLAY_TEST, 0x00); // No test
    send_command(&mut spi, &mut load4, REG_INTENSITY, 0x01);   // Medium intensity

    for i in 1..=8 {
        send_command(&mut spi, &mut load4, i, 0x00);
    }

    Timer::after(Duration::from_millis(1000)).await;
    draw(&mut spi, &mut load1, &LETTER_P);
    draw(&mut spi, &mut load2, &LETTER_M);
    draw(&mut spi, &mut load3, &HEART);
    draw(&mut spi, &mut load4, &LETTER_I);
    loop {
        if let Some(dist) = measure_distance(&mut trig, &echo).await {
            info!("Measured distance: {} cm", dist);
        } else {
            info!("Measurement timeout");
        }
        if let Some(dist) = measure_distance(&mut trig2, &echo2).await {
            info!("Measured distance 2: {} cm", dist);
        } else {
            info!("Measurement timeout");
        }
        if let Some(dist) = measure_distance(&mut trig3, &echo3).await {
            info!("Measured distance 3: {} cm", dist);
        } else {
            info!("Measurement timeout");
        }

        if button_red.is_low() {
            info!("Buton roșu apăsat");
            for _ in 0..100 {
                buzzer.set_high();
                Timer::after(Duration::from_micros(1000)).await;
                buzzer.set_low();
                Timer::after(Duration::from_micros(1000)).await;
        }
        } else {
            //info!("Buton roșu lăsat");
        }

        if button_blue.is_low() {
            info!("Buton albastru apăsat");
            for _ in 0..500 {
                buzzer.set_high();
                Timer::after(Duration::from_micros(1000)).await;
                buzzer.set_low();
                Timer::after(Duration::from_micros(1000)).await;
            }
        } else {
            //info!("Buton albastru lăsat");
        }

        Timer::after(Duration::from_millis(1000)).await;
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

fn draw<SPI: embedded_hal_1::spi::SpiBus<u8>>(
    spi: &mut SPI,
    load: &mut Output<'_>,
    data: &[u8; 8],
) {
    for (i, &row) in data.iter().enumerate() {
        send_command(spi, load, (i as u8) + 1, row);
    }
}

async fn measure_distance(trig: &mut Output<'_>, echo: &Input<'_>) -> Option<u32> {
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
            return None; // Timeout
        }
    }
    let echo_start = Instant::now();

    // Wait for echo to go low
    while echo.is_high() {
        if Instant::now().duration_since(echo_start).as_micros() > 100_000 {
            return None; // Timeout
        }
    }
    let duration = Instant::now().duration_since(echo_start).as_micros();

    // Sound speed: 343 m/s = 0.0343 cm/us
    // Distance = (duration / 2) * 0.0343
    let distance_cm = (duration / 2) as u32 * 343 / 10_000;

    Some(distance_cm)
}
