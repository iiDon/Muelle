//! The time and date in the Dock (issue #159): a card beside the weather,
//! in the same retained window (`weather::Card`). The app redraws it once a
//! minute, on the minute (`app/clock.rs`).
use crate::{
    gfx::{Gfx, Ink},
    weather::{Face as Paint, Key, label},
};
use anyhow::Result;
use muelle_shell::system;
use windows::{
    UI::{Color, Composition::ContainerVisual},
    core::w,
};
use windows_numerics::Vector2;

/// Fork: PixelPerch's tail of the bar, in its units (DIP at a 28-px icon):
/// divider 13, chevron 26, mic 30, network 30, volume 30, settings 30,
/// clock 74.
pub const STATUS_UNITS: f32 = 233.0;
/// Where the clock starts in those units; before it, the status icons.
pub const CLOCK_FROM: f32 = 159.0;

static STATUS_TRAY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the clock card carries PixelPerch's status icons (the flat
/// Midnight bar).
pub fn status_tray() -> bool {
    STATUS_TRAY.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_status_tray(on: bool) {
    STATUS_TRAY.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// The clock as it reads now.
pub struct Face {
    /// Fork: "7:39 PM" and "12/13/2026", for the status-tray layout.
    short_time: String,
    short_date: String,
    network: char,
    time: String,
    marker: String,
    /// "Mar, 8 dic." beside the weather; "8 dic." on a narrow side Dock.
    date: String,
    /// What a screen reader reads with the time: the full date.
    long_date: String,
}

impl Face {
    pub fn now(compact: bool) -> Self {
        let lines = system::clock_lines(if compact {
            w!("d MMM")
        } else {
            w!("ddd, d MMM")
        });
        let (short_time, short_date) = system::short_time_date();
        let network = match muelle_shell::status::network() {
            muelle_shell::status::Network::Ethernet => '\u{E839}',
            muelle_shell::status::Network::Wifi { bars, .. } => match bars {
                0 | 1 => '\u{E871}',
                2 => '\u{E872}',
                3 => '\u{E873}',
                _ => '\u{E701}',
            },
            _ => '\u{E701}',
        };
        Self {
            short_time,
            short_date,
            network,
            time: lines.time,
            marker: lines.marker,
            // "ma., 8 dic." reads as "Ma, 8 dic": abbreviations need no dots
            // on a line of their own.
            date: lines.date.replace('.', ""),
            long_date: system::long_date(),
        }
    }
}

impl Face {
    /// Fork: PixelPerch's tail: a faint divider, the chevron, mic, network,
    /// volume and settings glyphs, then the time over the short date.
    fn paint_status(
        &self,
        gfx: &Gfx,
        root: &ContainerVisual,
        size: Vector2,
        ink: Ink,
    ) -> Result<()> {
        let (width, height) = (size.X, size.Y);
        // One PixelPerch unit, in pixels.
        let d = width / STATUS_UNITS;
        let dim = if matches!(ink, Ink::Dark) {
            Color {
                A: 80,
                R: 0,
                G: 0,
                B: 0,
            }
        } else {
            Color {
                A: 80,
                R: 255,
                G: 255,
                B: 255,
            }
        };
        // The divider: 1 wide, 40% of the height, from 30% down.
        let line = gfx.compositor.CreateSpriteVisual()?;
        line.SetSize(Vector2::new(
            (1.0 * d).max(1.0).round(),
            (height * 0.4).round(),
        ))?;
        line.SetOffset(windows_numerics::Vector3::new(
            (6.5 * d).round(),
            (height * 0.3).round(),
            0.0,
        ))?;
        line.SetBrush(&gfx.compositor.CreateColorBrushWithColor(dim)?)?;
        root.Children()?.InsertAtTop(&line)?;
        // Glyph cells: (start, width, glyph, size).
        let cells = [
            (13.0, 26.0, '\u{E96D}', 12.0),
            (39.0, 30.0, '\u{E720}', 15.0),
            (69.0, 30.0, self.network, 15.0),
            (99.0, 30.0, '\u{E994}', 15.0),
            (129.0, 30.0, '\u{E9E9}', 15.0),
        ];
        for (start, cell, glyph, font) in cells {
            // `glyph_brush` draws a 15-pt glyph in an 18-unit box.
            let brush = gfx.glyph_brush(&[(glyph, 1.0)], font * d / 15.0, ink)?;
            let x = (start + cell / 2.0) * d - brush.width / 2.0;
            let y = (height - brush.height) / 2.0;
            label(gfx, root, brush, x.round(), y.round(), 1.0)?;
        }
        // The clock: two 16-unit lines of 12-unit text, centred.
        let room = 74.0 * d;
        let time = gfx.text_brush_fitted(&self.short_time, d, 12.0, false, ink, room)?;
        let date = gfx.text_brush_fitted(&self.short_date, d, 12.0, false, ink, room)?;
        let middle = height / 2.0;
        let centre = (CLOCK_FROM + 37.0) * d;
        let (tw, th) = (time.width, time.height);
        let (dw, dh) = (date.width, date.height);
        label(
            gfx,
            root,
            time,
            (centre - tw / 2.0).round(),
            (middle - 8.0 * d - th / 2.0).round(),
            1.0,
        )?;
        label(
            gfx,
            root,
            date,
            (centre - dw / 2.0).round(),
            (middle + 8.0 * d - dh / 2.0).round(),
            0.62,
        )?;
        Ok(())
    }
}

impl Paint for Face {
    fn paint(&self, gfx: &Gfx, key: Key, root: &ContainerVisual, size: Vector2) -> Result<()> {
        let (width, height) = (size.X, size.Y);
        // A quiet tile on the Dock's own glass: darker on a dark Dock,
        // lighter on a light one, with the text in the Dock's ink.
        let (tint, ink) = if key.look.light {
            (
                Color {
                    A: 120,
                    R: 255,
                    G: 255,
                    B: 255,
                },
                Ink::Dark,
            )
        } else {
            (
                Color {
                    A: 72,
                    R: 0,
                    G: 0,
                    B: 0,
                },
                Ink::Light,
            )
        };
        // Fork: on the flat Midnight bar the clock is plain text, no tile.
        if key.look.material != crate::appearance::Material::Midnight {
            let tile = gfx.compositor.CreateSpriteVisual()?;
            tile.SetSize(size)?;
            tile.SetBrush(&gfx.compositor.CreateColorBrushWithColor(tint)?)?;
            root.Children()?.InsertAtTop(&tile)?;
        }

        let compact = key.placement.compact;
        if !compact && status_tray() {
            return self.paint_status(gfx, root, size, ink);
        }
        let u = if compact { width } else { height } / 48.0;
        let room = (width - 8.0 * u).max(1.0);
        let fit = |text: &str, font: f32, bold: bool| {
            gfx.text_brush_fitted(text, u, font, bold, ink, room)
        };
        let time = fit(&self.time, if compact { 15.0 } else { 21.0 }, true)?;
        let marker = (!self.marker.is_empty())
            .then(|| fit(&self.marker, if compact { 9.0 } else { 10.0 }, false))
            .transpose()?;
        let date = fit(&self.date, if compact { 10.0 } else { 11.0 }, false)?;
        let gap = 1.0 * u;
        if compact {
            // Stacked and centred: time, then the marker, then the date.
            let lines = [Some(&time), marker.as_ref(), Some(&date)];
            let total: f32 = lines.iter().flatten().map(|line| line.height).sum::<f32>()
                + gap * (lines.iter().flatten().count() - 1) as f32;
            let mut y = ((height - total) / 2.0).max(0.0);
            for (line, opacity) in [(Some(time), 1.0), (marker, 0.8), (Some(date), 0.78)] {
                if let Some(line) = line {
                    let (x, h) = (((width - line.width) / 2.0).max(0.0), line.height);
                    label(gfx, root, line, x, y, opacity)?;
                    y += h + gap;
                }
            }
        } else {
            // The time, with a small marker after it, over the date.
            let marker_width = marker.as_ref().map_or(0.0, |m| m.width + 2.0 * u);
            let total = time.height + gap + date.height;
            let top = ((height - total) / 2.0).max(0.0);
            let x = ((width - time.width - marker_width) / 2.0).max(0.0);
            let date_y = top + time.height + gap;
            let date_x = ((width - date.width) / 2.0).max(0.0);
            let (time_width, time_height) = (time.width, time.height);
            label(gfx, root, time, x, top, 1.0)?;
            if let Some(marker) = marker {
                // On the time's baseline, near enough: its lower part.
                let y = top + time_height - marker.height - 2.0 * u;
                label(gfx, root, marker, x + time_width + 2.0 * u, y, 0.8)?;
            }
            label(gfx, root, date, date_x, date_y, 0.78)?;
        }
        Ok(())
    }

    fn caption(&self, _key: Key) -> String {
        if status_tray() {
            return format!("{}, {}", self.short_time, self.long_date);
        }
        if self.marker.is_empty() {
            format!("{}, {}", self.time, self.long_date)
        } else {
            format!("{} {}, {}", self.time, self.marker, self.long_date)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Face;
    use crate::{
        appearance::{Look, Material},
        gfx::Gfx,
        weather::{Card, Key, Placement},
    };
    use anyhow::Result;
    use windows::Win32::{
        Foundation::RECT,
        System::WinRT::{
            CreateDispatcherQueueController, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT,
            DispatcherQueueOptions,
        },
    };

    /// Draws the four clocks (wide and narrow, dark and light) at the top
    /// left of the screen; with `MUELLE_CLOCK_SHOT` set they stay a moment
    /// to be captured.
    #[test]
    #[ignore = "native: draws on screen"]
    fn native_clock_cards_draw_the_time_and_date() -> Result<()> {
        let _queue = unsafe {
            CreateDispatcherQueueController(DispatcherQueueOptions {
                dwSize: size_of::<DispatcherQueueOptions>() as u32,
                threadType: DQTYPE_THREAD_CURRENT,
                apartmentType: DQTAT_COM_STA,
            })?
        };
        let gfx = Gfx::new()?;
        let scale = 1.5;

        let mut cards = Vec::new();
        let mut x = 40;
        for light in [false, true] {
            for compact in [false, true] {
                let (width, height) = if compact { (48.0, 72.0) } else { (105.6, 48.0) };
                let bounds = RECT {
                    left: x,
                    top: 40,
                    right: x + (width * scale) as i32,
                    bottom: 40 + (height * scale) as i32,
                };
                x = bounds.right + 20;
                let key = Key {
                    placement: Placement { bounds, compact },
                    screen: RECT {
                        left: 0,
                        top: 0,
                        right: 4000,
                        bottom: 4000,
                    },
                    look: Look {
                        material: Material::Standard,
                        light,
                        glass: crate::appearance::Glass::Blurred,
                    },
                    scale,
                    revision: 0,
                    language: muelle_config::Language::Es,
                    temperature_unit: Default::default(),
                };
                let face = Face::now(compact);
                assert!(!face.time.is_empty() && !face.date.is_empty());
                cards.push(Card::new(&gfx, key, &face)?);
            }
        }
        if std::env::var_os("MUELLE_CLOCK_SHOT").is_some() {
            use windows::Win32::UI::WindowsAndMessaging::{
                DispatchMessageW, MSG, PM_REMOVE, PeekMessageW,
            };
            // The compositor commits on this thread's messages.
            let until = std::time::Instant::now() + std::time::Duration::from_secs(4);
            while std::time::Instant::now() < until {
                let mut msg = MSG::default();
                // SAFETY: Pumps this thread's own queue.
                unsafe {
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        DispatchMessageW(&msg);
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(16));
            }
        }
        drop(cards);
        Ok(())
    }
}
