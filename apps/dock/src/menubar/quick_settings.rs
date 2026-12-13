//! Fork: Muelle's own Quick Settings, drawn in the bar's glass under the
//! control-center icon, in place of Windows' Win+A flyout.
//!
//! Toggles for Wi-Fi, Bluetooth and airplane mode, the power mode, the
//! volume, one brightness slider per screen, and a way to Windows Settings.
//! It opens and closes with the same spring and fade as Muelle's other
//! panels.
use anyhow::Result;
use muelle_shell::{brightness, power_mode, status::Network, wifi};
use windows::{UI::Composition::VisualCollection, core::Interface};

use crate::{
    gfx::{Gfx, Ink},
    strings,
};

use super::{
    IslandAction, Look, MenuBar, Span, VolumeControls, VolumeTrack, glyph,
    island::IslandGeometry,
    paint::{add_rounded_box, add_visual, retained_rounded_box, rgba},
};

const WIDTH: f32 = 340.0;
const INSET: f32 = 14.0;
const PAD_TOP: f32 = 14.0;
const PAD_BOTTOM: f32 = 8.0;
const TILE_HEIGHT: f32 = 68.0;
const TILE_GAP: f32 = 8.0;
const TILE_RADIUS: f32 = 12.0;
const MODE_ROW: f32 = 44.0;
const MODE_HEIGHT: f32 = 30.0;
const SEPARATOR_ROW: f32 = 13.0;
const VOLUME_ROW: f32 = 36.0;
const BRIGHTNESS_ROW: f32 = 50.0;
const ACTION_ROW: f32 = 28.0;
const SUN: char = '\u{E706}';
const WIFI: char = '\u{E701}';

/// A button of the panel's top row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum QuickTile {
    Wifi,
    Bluetooth,
    Airplane,
    /// One of the three power modes, by its place in `PowerMode::ALL`.
    Mode(usize),
    /// Windows Settings.
    Settings,
}

/// What the panel shows, read when the bar redraws: a change redraws it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct QuickState {
    pub screens: Vec<brightness::Display>,
    pub wifi_on: bool,
    /// The power modes, when Windows offers them, and the one in effect.
    pub modes: Option<Option<power_mode::PowerMode>>,
}

impl QuickState {
    pub(super) fn read() -> Self {
        Self {
            screens: brightness::displays(),
            wifi_on: wifi::snapshot().power == wifi::Power::On,
            modes: power_mode::current(),
        }
    }
}

fn accent() -> windows::UI::Color {
    rgba(37, 99, 235, 255)
}

/// The panel's height for `screens` brightness sliders, with the power
/// mode row when Windows offers power modes, in logical pixels.
pub(super) fn quick_settings_height(screens: usize, modes: bool) -> f32 {
    PAD_TOP
        + TILE_HEIGHT
        + if modes { MODE_ROW } else { 10.0 }
        + SEPARATOR_ROW
        + VOLUME_ROW
        + BRIGHTNESS_ROW * screens as f32
        + SEPARATOR_ROW
        + ACTION_ROW
        + PAD_BOTTOM
}

/// The panel centred under the icon at `center`, kept inside the bar.
pub(super) fn quick_settings_span_under(center: f32, width: f32, scale: f32) -> Span {
    let px = |value: f32| (value * scale).round();
    let panel = px(WIDTH);
    let margin = px(8.0);
    let left = (center - panel / 2.0)
        .round()
        .clamp(margin, (width - margin - panel).max(margin));
    Span {
        left,
        right: left + panel,
    }
}

impl MenuBar {
    /// A Quick Settings button was clicked; the panel redraws after.
    pub(super) fn quick_tile_clicked(&mut self, tile: QuickTile) {
        let airplane = self.status.network == Network::Airplane;
        match tile {
            QuickTile::Wifi => {
                wifi::set_power(airplane || wifi::snapshot().power != wifi::Power::On)
            }
            QuickTile::Bluetooth => wifi::set_bluetooth(!self.status.bluetooth_on),
            QuickTile::Airplane => wifi::set_airplane(!airplane),
            QuickTile::Mode(index) => {
                if let Some(&mode) = power_mode::PowerMode::ALL.get(index)
                    && !power_mode::set(mode)
                {
                    muelle_shell::log::line(
                        "Quick Settings: Windows did not accept the power mode",
                    );
                }
            }
            QuickTile::Settings => {}
        }
    }

    pub(super) fn draw_quick_settings(
        &mut self,
        gfx: &Gfx,
        layers: &VisualCollection,
        geometry: IslandGeometry,
        look: &Look,
    ) -> Result<()> {
        let px = |v| geometry.px(v);
        let text = strings::text();
        let mut y = px(PAD_TOP);

        // Top row: three toggles.
        let airplane = look.status.network == Network::Airplane;
        let state = look.quick.clone().unwrap_or_else(QuickState::read);
        let wifi_on = !airplane && state.wifi_on;
        let tiles = [
            (QuickTile::Wifi, WIFI, text.network_wifi, wifi_on),
            (
                QuickTile::Bluetooth,
                glyph::BLUETOOTH,
                "Bluetooth",
                look.status.bluetooth_on,
            ),
            (
                QuickTile::Airplane,
                glyph::AIRPLANE,
                text.network_airplane,
                airplane,
            ),
        ];
        let room = geometry.width - px(2.0 * INSET);
        let tile_width = ((room - px(TILE_GAP) * 2.0) / 3.0).floor();
        for (index, (tile, symbol, label, on)) in tiles.into_iter().enumerate() {
            let x = px(INSET) + (tile_width + px(TILE_GAP)) * index as f32;
            self.quick_tile(gfx, layers, geometry, x, y, tile_width, symbol, label, on)?;
            self.island_hits.push(geometry.hit(
                x,
                y,
                tile_width,
                px(TILE_HEIGHT),
                IslandAction::Quick(tile),
            ));
        }
        y += px(TILE_HEIGHT) + px(10.0);

        // Power mode: three segments, the one in effect filled. Windows
        // offers them only on its Balanced plan (not, say, AtlasOS's own).
        if let Some(current) = state.modes {
            let segment = (room / 3.0).floor();
            let height = px(MODE_HEIGHT);
            add_rounded_box(
                &gfx.compositor,
                layers,
                px(INSET),
                y,
                segment * 3.0,
                height,
                height / 2.0,
                geometry.control_fill(),
                None,
            )?;
            for (index, (mode, label)) in power_mode::PowerMode::ALL
                .iter()
                .zip(text.power_modes)
                .enumerate()
            {
                let x = px(INSET) + segment * index as f32;
                let chosen = current == Some(*mode);
                if chosen {
                    add_rounded_box(
                        &gfx.compositor,
                        layers,
                        x + px(2.0),
                        y + px(2.0),
                        segment - px(4.0),
                        height - px(4.0),
                        (height - px(4.0)) / 2.0,
                        accent(),
                        None,
                    )?;
                }
                let ink = if chosen { Ink::Light } else { geometry.ink() };
                let brush = gfx.text_brush_fitted(
                    label,
                    geometry.scale,
                    10.5,
                    chosen,
                    ink,
                    segment - px(10.0),
                )?;
                add_visual(
                    &gfx.compositor,
                    layers,
                    &brush.brush.cast()?,
                    (x + (segment - brush.width) / 2.0).round(),
                    (y + (height - brush.height) / 2.0).round(),
                    brush.width,
                    brush.height,
                )?;
                self.island_hits.push(geometry.hit(
                    x,
                    y,
                    segment,
                    height,
                    IslandAction::Quick(QuickTile::Mode(index)),
                ));
            }
            y += px(MODE_ROW) - px(10.0);
        }
        self.separator(gfx, layers, geometry, y + px(2.0))?;
        y += px(SEPARATOR_ROW);

        // Volume, as on the player card.
        self.draw_card_volume(
            gfx,
            layers,
            geometry,
            px(INSET),
            room,
            y + px(VOLUME_ROW) / 2.0,
        )?;
        y += px(VOLUME_ROW);

        // One brightness slider per screen, left to right.
        self.brightness_controls.clear();
        for (index, display) in state.screens.iter().enumerate() {
            self.brightness_row(
                gfx,
                layers,
                geometry,
                y,
                index,
                &display.name,
                display.percent,
            )?;
            y += px(BRIGHTNESS_ROW);
        }

        self.separator(gfx, layers, geometry, y + px(2.0))?;
        y += px(SEPARATOR_ROW);
        self.action_row(
            gfx,
            layers,
            geometry,
            y,
            text.system_windows_settings,
            IslandAction::Quick(QuickTile::Settings),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn quick_tile(
        &self,
        gfx: &Gfx,
        layers: &VisualCollection,
        geometry: IslandGeometry,
        x: f32,
        y: f32,
        width: f32,
        symbol: char,
        label: &str,
        on: bool,
    ) -> Result<()> {
        let px = |v| geometry.px(v);
        let c = &gfx.compositor;
        let height = px(TILE_HEIGHT);
        let (fill, border, ink) = if on {
            (accent(), None, Ink::Light)
        } else {
            (
                geometry.control_fill(),
                Some(geometry.border()),
                geometry.ink(),
            )
        };
        add_rounded_box(
            c,
            layers,
            x,
            y,
            width,
            height,
            px(TILE_RADIUS),
            fill,
            border,
        )?;
        let icon = gfx.glyph_brush(&[(symbol, 1.0)], geometry.scale, ink)?;
        add_visual(
            c,
            layers,
            &icon.brush.cast()?,
            (x + (width - icon.width) / 2.0).round(),
            (y + px(14.0)).round(),
            icon.width,
            icon.height,
        )?;
        let text =
            gfx.text_brush_fitted(label, geometry.scale, 10.5, false, ink, width - px(10.0))?;
        add_visual(
            c,
            layers,
            &text.brush.cast()?,
            (x + (width - text.width) / 2.0).round(),
            (y + height - px(12.0) - text.height).round(),
            text.width,
            text.height,
        )?
        .SetOpacity(if on { 1.0 } else { 0.85 })?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn brightness_row(
        &mut self,
        gfx: &Gfx,
        layers: &VisualCollection,
        geometry: IslandGeometry,
        y: f32,
        index: usize,
        name: &str,
        percent: u8,
    ) -> Result<()> {
        let px = |v| geometry.px(v);
        let c = &gfx.compositor;
        let left = px(INSET);
        let room = geometry.width - px(2.0 * INSET);
        let title =
            gfx.text_brush_fitted(name, geometry.scale, 10.5, false, geometry.ink(), room)?;
        add_visual(
            c,
            layers,
            &title.brush.cast()?,
            left,
            y + px(4.0),
            title.width,
            title.height,
        )?
        .SetOpacity(0.7)?;
        let center_y = y + px(32.0);
        let sun = gfx.glyph_brush(&[(SUN, 1.0)], geometry.scale, geometry.ink())?;
        add_visual(
            c,
            layers,
            &sun.brush.cast()?,
            left.round(),
            (center_y - sun.height / 2.0).round(),
            sun.width,
            sun.height,
        )?
        .SetOpacity(0.88)?;
        let start = (left + sun.width + px(10.0)).round();
        let length = (left + room - start).max(px(1.0));
        let top = (center_y - px(2.0)).round();
        add_rounded_box(
            c,
            layers,
            start,
            top,
            length,
            px(4.0),
            px(2.0),
            geometry.control_fill(),
            None,
        )?;
        let (_, fill) = retained_rounded_box(
            c,
            layers,
            start,
            top,
            length,
            px(4.0),
            px(2.0),
            if geometry.light {
                rgba(40, 48, 58, 220)
            } else {
                rgba(240, 244, 250, 235)
            },
            None,
        )?;
        let mut controls = VolumeControls {
            fill,
            value: None,
            geometry,
            length,
            horizontal: true,
            position_percent: None,
            label_percent: percent,
        };
        controls.move_to(percent)?;
        self.brightness_controls.push(controls);
        self.island_hits.push(geometry.hit(
            start - px(4.0),
            center_y - px(10.0),
            length + px(8.0),
            px(20.0),
            IslandAction::Volume(VolumeTrack {
                start: geometry.left + start,
                end: geometry.left + start + length,
                across: geometry.top + center_y,
                horizontal: true,
                brightness: Some(index as u8),
            }),
        ));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panel_grows_by_one_row_per_screen() {
        assert_eq!(
            quick_settings_height(3, true) - quick_settings_height(0, true),
            3.0 * BRIGHTNESS_ROW
        );
    }

    #[test]
    fn the_panel_stays_inside_the_bar() {
        let span = quick_settings_span_under(2550.0, 2560.0, 1.0);
        assert_eq!(span.right, 2552.0);
        assert_eq!(span.right - span.left, WIDTH);
    }
}
