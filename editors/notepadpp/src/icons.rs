//! The icons of the design hierarchy panel, drawn in code: a colored badge
//! with a letter, a square for tops and groups, a disc for instances. Each
//! [`Icon`] matches a codicon of the VS Code view.

/// What a node of the hierarchy is, for its icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    /// A top entity (`symbol-class` in VS Code).
    TopEntity,
    /// A top without ports (`beaker`).
    Testbench,
    /// A top Verilog module (`symbol-structure`).
    TopModule,
    /// An instance of an entity (`symbol-module`).
    EntityInstance,
    /// A component instance (`symbol-interface`).
    ComponentInstance,
    /// A configuration instance (`settings-gear`).
    ConfigurationInstance,
    /// A Verilog module instance (`circuit-board`).
    ModuleInstance,
    /// A generate statement (`symbol-array`).
    Generate,
    /// A block statement (`symbol-namespace`).
    Block,
    /// An instance of nothing in the project (`warning`).
    NotFound,
    /// An entity instantiating itself further up (`sync`).
    Recursive,
    /// Not expanded: the tree is too deep or large (`ellipsis`).
    Truncated,
}

impl Icon {
    /// In image list order.
    pub const ALL: [Icon; 12] = [
        Icon::TopEntity,
        Icon::Testbench,
        Icon::TopModule,
        Icon::EntityInstance,
        Icon::ComponentInstance,
        Icon::ConfigurationInstance,
        Icon::ModuleInstance,
        Icon::Generate,
        Icon::Block,
        Icon::NotFound,
        Icon::Recursive,
        Icon::Truncated,
    ];

    pub fn index(self) -> usize {
        Icon::ALL.iter().position(|&i| i == self).unwrap_or(0)
    }

    /// Square, color (0xRRGGBB) and letter.
    fn badge(self) -> (bool, u32, u8) {
        const BLUE: u32 = 0x2F6FDB;
        const ORANGE: u32 = 0xD9772B;
        const GRAY: u32 = 0x7A7F87;
        match self {
            Icon::TopEntity => (true, BLUE, b'E'),
            Icon::Testbench => (true, 0x2E9E44, b'T'),
            Icon::TopModule => (true, ORANGE, b'M'),
            Icon::EntityInstance => (false, BLUE, b'E'),
            Icon::ComponentInstance => (false, 0x1B9AAA, b'C'),
            Icon::ConfigurationInstance => (false, GRAY, b'F'),
            Icon::ModuleInstance => (false, ORANGE, b'M'),
            Icon::Generate => (true, 0xC9A227, b'G'),
            Icon::Block => (true, 0x5B6B82, b'B'),
            Icon::NotFound => (false, 0xD64541, b'!'),
            Icon::Recursive => (false, 0x8E5CC4, b'R'),
            Icon::Truncated => (false, GRAY, b'.'),
        }
    }
}

/// 5x5 glyphs, one row per entry, bit 4 the leftmost column.
fn glyph(letter: u8) -> [u8; 5] {
    match letter {
        b'E' => [0b11111, 0b10000, 0b11110, 0b10000, 0b11111],
        b'T' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100],
        b'M' => [0b10001, 0b11011, 0b10101, 0b10001, 0b10001],
        b'C' => [0b01111, 0b10000, 0b10000, 0b10000, 0b01111],
        b'F' => [0b11111, 0b10000, 0b11110, 0b10000, 0b10000],
        b'G' => [0b01111, 0b10000, 0b10011, 0b10001, 0b01111],
        b'B' => [0b11110, 0b10001, 0b11110, 0b10001, 0b11110],
        b'!' => [0b00100, 0b00100, 0b00100, 0b00000, 0b00100],
        b'R' => [0b11110, 0b10001, 0b11110, 0b10100, 0b10010],
        // An ellipsis.
        _ => [0b00000, 0b00000, 0b00000, 0b00000, 0b10101],
    }
}

/// The icon as `size` x `size` pixels, 0xAARRGGBB, top row first.
pub fn pixels(icon: Icon, size: usize) -> Vec<u32> {
    let (square, color, letter) = icon.badge();
    let glyph = glyph(letter);
    let mut out = vec![0u32; size * size];
    for y in 0..size {
        for x in 0..size {
            // The center of the pixel in a 16-unit box.
            let u = (x as f32 + 0.5) * 16.0 / size as f32;
            let v = (y as f32 + 0.5) * 16.0 / size as f32;
            let inside = if square {
                // A square from 1 to 15 with corners rounded by 3.
                let dx = (u - 8.0).abs() - 4.0;
                let dy = (v - 8.0).abs() - 4.0;
                let (dx, dy) = (dx.max(0.0), dy.max(0.0));
                (u - 8.0).abs() <= 7.0 && (v - 8.0).abs() <= 7.0 && dx * dx + dy * dy <= 9.0
            } else {
                (u - 8.0).powi(2) + (v - 8.0).powi(2) <= 7.4 * 7.4
            };
            if !inside {
                continue;
            }
            // The glyph, 2 units a dot, from (3, 3).
            let (gx, gy) = ((u - 3.0) / 2.0, (v - 3.0) / 2.0);
            let ink = (0.0..5.0).contains(&gx)
                && (0.0..5.0).contains(&gy)
                && glyph[gy as usize] & (0b10000 >> gx as usize) != 0;
            out[y * size + x] = 0xFF00_0000 | if ink { 0xFFFFFF } else { color };
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_differ_and_scale() {
        let drawn: Vec<Vec<u32>> = Icon::ALL.iter().map(|&i| pixels(i, 16)).collect();
        for (i, a) in drawn.iter().enumerate() {
            assert!(a.contains(&0xFFFF_FFFF), "{:?} has no letter", Icon::ALL[i]);
            assert_eq!(a[0], 0, "{:?} fills its corner", Icon::ALL[i]);
            for b in &drawn[i + 1..] {
                assert_ne!(a, b);
            }
            assert_eq!(Icon::ALL[i].index(), i);
        }
        assert_eq!(pixels(Icon::Block, 32).len(), 32 * 32);
    }
}
