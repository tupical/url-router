/// Генерирует простую чёткую 32x32 RGBA-иконку (активную сине-бирюзовую или серую).
pub fn generate_rgba_icon(enabled: bool) -> (Vec<u8>, u32, u32) {
    let size = 32u32;
    let mut data = vec![0u8; (size * size * 4) as usize];

    let (bg_r, bg_g, bg_b) = if enabled {
        (37u8, 150u8, 190u8)
    } else {
        (120u8, 125u8, 132u8)
    };
    let (accent_r, accent_g, accent_b) = if enabled {
        (255u8, 255u8, 255u8)
    } else {
        (215u8, 218u8, 222u8)
    };

    let cx = 15.5f32;
    let cy = 15.5f32;
    let outer_r = 14.5f32;

    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            let idx = ((y * size + x) * 4) as usize;

            if dist <= outer_r {
                let mut r = bg_r;
                let mut g = bg_g;
                let mut b = bg_b;

                // Рисуем стилизованную развилку маршрутизатора (стрелка влево -> две ветки вправо)
                let is_stem = y >= 14 && y <= 17 && x >= 7 && x <= 16;
                let is_upper_branch = x >= 15 && x <= 23 && ((y as i32) - (25 - x as i32)).abs() <= 1 && y >= 8 && y <= 16;
                let is_lower_branch = x >= 15 && x <= 23 && ((y as i32) - (x as i32 + 6)).abs() <= 1 && y >= 15 && y <= 23;
                let is_upper_dot = ((x as f32 - 22.5).powi(2) + (y as f32 - 9.5).powi(2)).sqrt() <= 2.6;
                let is_lower_dot = ((x as f32 - 22.5).powi(2) + (y as f32 - 21.5).powi(2)).sqrt() <= 2.6;

                if is_stem || is_upper_branch || is_lower_branch || is_upper_dot || is_lower_dot {
                    r = accent_r;
                    g = accent_g;
                    b = accent_b;
                }

                // Мягкий край круга
                let alpha = if dist > outer_r - 1.0 {
                    ((outer_r - dist).clamp(0.0, 1.0) * 255.0) as u8
                } else {
                    255u8
                };

                data[idx] = r;
                data[idx + 1] = g;
                data[idx + 2] = b;
                data[idx + 3] = alpha;
            }
        }
    }

    (data, size, size)
}
