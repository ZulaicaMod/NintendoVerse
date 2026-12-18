//! Mando (gilrs): botones del juego como máscara de bits y navegación por los menús.

use gilrs::{Axis, Button, EventType, Gilrs};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Nav {
    Left,
    Right,
    Up,
    Down,
    Accept,
    Back,
}

pub struct Pads {
    gilrs: Option<Gilrs>,
}

impl Pads {
    pub fn new() -> Self {
        Self { gilrs: Gilrs::new().ok() }
    }

    /// Devuelve (botones del juego, acciones de menú desde la última llamada).
    /// `snes_layout`: Oeste/Norte hacen de Y/X (en NES siguen haciendo de B/A).
    pub fn poll(&mut self, snes_layout: bool) -> (u16, Vec<Nav>) {
        let Some(g) = self.gilrs.as_mut() else {
            return (0, Vec::new());
        };
        let mut nav = Vec::new();
        while let Some(ev) = g.next_event() {
            if let EventType::ButtonPressed(b, _) = ev.event {
                match b {
                    Button::DPadLeft => nav.push(Nav::Left),
                    Button::DPadRight => nav.push(Nav::Right),
                    Button::DPadUp => nav.push(Nav::Up),
                    Button::DPadDown => nav.push(Nav::Down),
                    Button::South | Button::Start => nav.push(Nav::Accept),
                    Button::East => nav.push(Nav::Back),
                    _ => {}
                }
            }
        }

        let mut mask = 0u16;
        if let Some((_, gp)) = g.gamepads().next() {
            let down = |b: Button| gp.is_pressed(b);
            if down(Button::South) || (!snes_layout && down(Button::West)) {
                mask |= 2; // B
            }
            if down(Button::East) || (!snes_layout && down(Button::North)) {
                mask |= 1; // A
            }
            if snes_layout {
                if down(Button::North) {
                    mask |= 256; // X
                }
                if down(Button::West) {
                    mask |= 512; // Y
                }
            }
            if down(Button::LeftTrigger) || down(Button::LeftTrigger2) {
                mask |= 1024; // L
            }
            if down(Button::RightTrigger) || down(Button::RightTrigger2) {
                mask |= 2048; // R
            }
            if down(Button::Select) {
                mask |= 4;
            }
            if down(Button::Start) {
                mask |= 8;
            }
            let x = gp.value(Axis::LeftStickX);
            let y = gp.value(Axis::LeftStickY);
            if down(Button::DPadUp) || y > 0.5 {
                mask |= 16;
            }
            if down(Button::DPadDown) || y < -0.5 {
                mask |= 32;
            }
            if down(Button::DPadLeft) || x < -0.5 {
                mask |= 64;
            }
            if down(Button::DPadRight) || x > 0.5 {
                mask |= 128;
            }
        }
        (mask, nav)
    }
}
