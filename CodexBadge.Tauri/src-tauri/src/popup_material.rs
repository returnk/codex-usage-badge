//! Static Binglan artwork on the popup's existing GDI surface.
use windows::Win32::{Foundation::RECT, Graphics::Gdi::*};

const WIDTH: i32 = 512;
const HEIGHT: i32 = 320;
const SLICE: i32 = 64;
const PANEL: &[u8] = include_bytes!("../assets/glass/panel.bgra");

fn pixels() -> &'static [u8] {
    // Already decoded, top-down and premultiplied. Keep its real contour and
    // translucency; GDI foreground is composited separately by render_layer.
    PANEL
}

pub(super) unsafe fn panel(dc: HDC, rect: RECT, dpi: u32) {
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    if width <= 0 || height <= 0 {
        return;
    }
    let border = crate::domain::dip_to_px(22.0, dpi)
        .min(width / 2)
        .min(height / 2);
    let xs = axis_coverage(WIDTH, width, border);
    let ys = axis_coverage(HEIGHT, height, border);
    let mut rendered = vec![0u8; (width * height * 4) as usize];
    // Average premultiplied color and alpha together over each destination
    // pixel's source footprint. Nearest-neighbor drops fractional contour
    // coverage; GDI HALFTONE filters RGB but does not preserve DIB alpha.
    for (y, rows) in ys.iter().enumerate() {
        for (x, columns) in xs.iter().enumerate() {
            let mut channels = [0.0; 4];
            for &(sy, wy) in rows {
                for &(sx, wx) in columns {
                    let source = &pixels()[(sy * WIDTH as usize + sx) * 4..][..4];
                    for c in 0..4 {
                        channels[c] += source[c] as f64 * wy * wx;
                    }
                }
            }
            for c in 0..4 {
                rendered[(y * width as usize + x) * 4 + c] = channels[c].round() as u8;
            }
        }
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    SetDIBitsToDevice(
        dc,
        rect.left,
        rect.top,
        width as u32,
        height as u32,
        0,
        0,
        0,
        height as u32,
        rendered.as_ptr().cast(),
        &info,
        DIB_RGB_COLORS,
    );
}

fn axis_coverage(source: i32, destination: i32, border: i32) -> Vec<Vec<(usize, f64)>> {
    let src = [0, SLICE, source - SLICE, source];
    let dst = [0, border, destination - border, destination];
    let mut samples = Vec::with_capacity(destination as usize);
    for segment in 0..3 {
        let count = dst[segment + 1] - dst[segment];
        if count == 0 {
            continue;
        }
        let scale = (src[segment + 1] - src[segment]) as f64 / count as f64;
        for index in 0..count {
            let start = src[segment] as f64 + index as f64 * scale;
            let end =
                (src[segment] as f64 + (index + 1) as f64 * scale).min(src[segment + 1] as f64);
            let first = (start.floor() as i32).max(src[segment]);
            let last = (end.ceil() as i32).min(src[segment + 1]);
            samples.push(
                (first..last)
                    .map(|pixel| {
                        (
                            pixel as usize,
                            (end.min((pixel + 1) as f64) - start.max(pixel as f64)) / scale,
                        )
                    })
                    .collect(),
            );
        }
    }
    samples
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axis_mapping_stays_normalized_inside_each_slice_at_small_and_large_sizes() {
        for source in [WIDTH, HEIGHT] {
            for destination in 1..=600 {
                for border in [
                    0,
                    1.min(destination / 2),
                    22.min(destination / 2),
                    destination / 2,
                ] {
                    let samples = axis_coverage(source, destination, border);
                    assert_eq!(samples.len(), destination as usize);
                    for (position, weights) in samples.iter().enumerate() {
                        let (first, last) = if position < border as usize {
                            (0, SLICE)
                        } else if position >= (destination - border) as usize {
                            (source - SLICE, source)
                        } else {
                            (SLICE, source - SLICE)
                        };
                        assert!(!weights.is_empty());
                        assert!(weights.iter().all(|&(pixel, weight)| {
                            (first as usize..last as usize).contains(&pixel)
                                && weight.is_finite() && weight > 0.0 && weight <= 1.0 + 1e-12
                        }), "out-of-slice sample at source {source}, destination {destination}, border {border}, position {position}");
                        let sum: f64 = weights.iter().map(|&(_, weight)| weight).sum();
                        assert!((sum - 1.0).abs() < 1e-9,
                            "non-normalized sample at source {source}, destination {destination}, border {border}, position {position}: {sum}");
                    }
                }
            }
        }
    }

    #[test]
    fn area_sampling_preserves_fractional_corner_coverage_that_gdi_scalers_lose() {
        unsafe {
            for dpi in [96, 120, 144, 168, 192] {
                let nearest = raster_corner(dpi, Some(COLORONCOLOR), (180.0, 108.0));
                let halftone = raster_corner(dpi, Some(HALFTONE), (180.0, 108.0));
                let area = raster_corner(dpi, None, (180.0, 108.0));
                let halftone_invalid_alpha = halftone
                    .chunks_exact(4)
                    .any(|p| p[..3].iter().any(|&c| c > p[3]));
                assert!(area
                    .chunks_exact(4)
                    .all(|p| p[..3].iter().all(|&c| c <= p[3])));
                let coverage = |pixels: &[u8]| {
                    pixels
                        .chunks_exact(4)
                        .filter(|p| p[3] > 0 && p[3] < 96)
                        .count()
                };
                let old_edge = coverage(&nearest);
                let new_edge = coverage(&area);
                let source_alpha: u64 = (0..SLICE)
                    .flat_map(|y| {
                        (0..SLICE).map(move |x| PANEL[((y * WIDTH + x) * 4 + 3) as usize] as u64)
                    })
                    .sum();
                let border = crate::domain::dip_to_px(22.0, dpi);
                let expected_alpha =
                    source_alpha as f64 * (border * border) as f64 / (SLICE * SLICE) as f64;
                let alpha_sum =
                    |pixels: &[u8]| pixels.chunks_exact(4).map(|p| p[3] as u64).sum::<u64>() as f64;
                let old_error = (alpha_sum(&nearest) - expected_alpha).abs();
                let new_error = (alpha_sum(&area) - expected_alpha).abs();
                eprintln!(
                    "DPI {dpi}: HALFTONE invalid premult alpha={halftone_invalid_alpha}; low-alpha corner coverage nearest={old_edge}, area={new_edge}; alpha-area error nearest={old_error:.1}, area={new_error:.1}"
                );
                assert!(
                    new_edge > old_edge,
                    "fractional contour coverage lost at DPI {dpi}"
                );
                assert!(
                    new_error < old_error,
                    "corner coverage area changed at DPI {dpi}"
                );
                assert!(new_error <= (border * border) as f64 / 2.0);
            }
        }
    }

    #[test]
    #[ignore = "local debug-profile drawing measurements"]
    fn measure_area_sampled_menu_and_hint_draws() {
        unsafe {
            for dpi in [96, 120, 144, 168, 192] {
                for size in [(180.0, 108.0), (259.0, 72.0)] {
                    let start = std::time::Instant::now();
                    for _ in 0..10 {
                        raster_corner(dpi, None, size);
                    }
                    eprintln!("DPI {dpi}, {size:?} DIP: {:.3} ms/draw (debug, includes DIB setup/readback)",
                        start.elapsed().as_secs_f64() * 100.0);
                }
            }
        }
    }

    unsafe fn raster_corner(
        dpi: u32,
        stretch: Option<STRETCH_BLT_MODE>,
        size: (f64, f64),
    ) -> Vec<u8> {
        let width = crate::domain::dip_to_px(size.0, dpi);
        let height = crate::domain::dip_to_px(size.1, dpi);
        let border = crate::domain::dip_to_px(22.0, dpi);
        let dc = CreateCompatibleDC(None);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
        let old = SelectObject(dc, HGDIOBJ(bitmap.0));
        std::ptr::write_bytes(bits, 0, (width * height * 4) as usize);
        if let Some(mode) = stretch {
            SetStretchBltMode(dc, mode);
            let _ = SetBrushOrgEx(dc, 0, 0, None);
            let source = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biWidth: WIDTH,
                    biHeight: -HEIGHT,
                    ..info.bmiHeader
                },
                ..Default::default()
            };
            StretchDIBits(
                dc,
                0,
                0,
                border,
                border,
                0,
                HEIGHT - SLICE,
                SLICE,
                SLICE,
                Some(PANEL.as_ptr().cast()),
                &source,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
        } else {
            panel(
                dc,
                RECT {
                    left: 0,
                    top: 0,
                    right: width,
                    bottom: height,
                },
                dpi,
            );
        }
        let _ = GdiFlush();
        let rendered = std::slice::from_raw_parts(bits.cast::<u8>(), (width * height * 4) as usize);
        let mut corner = Vec::with_capacity((border * border * 4) as usize);
        for y in 0..border {
            let offset = (y * width * 4) as usize;
            corner.extend_from_slice(&rendered[offset..offset + (border * 4) as usize]);
        }
        SelectObject(dc, old);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        let _ = DeleteDC(dc);
        corner
    }

    #[test]
    fn binglan_pixels_preserve_source_alpha_and_material_detail_without_decoding() {
        assert_eq!(PANEL.len(), (WIDTH * HEIGHT * 4) as usize);
        assert!(PANEL
            .chunks_exact(4)
            .all(|p| p[..3].iter().all(|&c| c <= p[3])));
        let cached = pixels();
        assert_eq!(cached.as_ptr(), pixels().as_ptr());
        assert_eq!(cached, PANEL);
        assert!(cached.chunks_exact(4).any(|p| p[3] == 0));
        assert!(cached.chunks_exact(4).any(|p| p[3] > 0 && p[3] < 255));
        let at = |x: usize, y: usize| &cached[(y * WIDTH as usize + x) * 4..][..4];
        assert_ne!(at(20, 160), at(256, 160));
        assert_ne!(at(256, 20), at(256, 160));
        assert!(at(256, 160)[0] > at(256, 160)[2]);
    }

    #[test]
    fn binglan_nine_slice_preserves_direction_alpha_and_bounds_at_each_dpi() {
        unsafe {
            for dpi in [96, 120, 144, 168, 192] {
                let width = crate::domain::dip_to_px(180.0, dpi) + 20;
                let height = crate::domain::dip_to_px(108.0, dpi) + 20;
                let dc = CreateCompatibleDC(None);
                let info = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: width,
                        biHeight: -height,
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let mut bits = std::ptr::null_mut();
                let bitmap =
                    CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
                let old = SelectObject(dc, HGDIOBJ(bitmap.0));
                std::ptr::write_bytes(bits, 0, (width * height * 4) as usize);
                let stretch_mode = GetStretchBltMode(dc);
                panel(
                    dc,
                    RECT {
                        left: 10,
                        top: 10,
                        right: width - 10,
                        bottom: height - 10,
                    },
                    dpi,
                );
                assert_eq!(GetStretchBltMode(dc), stretch_mode);
                let _ = GdiFlush();
                let rendered =
                    std::slice::from_raw_parts(bits.cast::<u8>(), (width * height * 4) as usize);
                for y in 0..height {
                    for x in 0..width {
                        let pixel = &rendered[((y * width + x) * 4) as usize..][..4];
                        if (10..width - 10).contains(&x) && (10..height - 10).contains(&y) {
                            assert!(pixel[..3].iter().all(|&c| c <= pixel[3]));
                        } else {
                            assert_eq!(pixel, &[0, 0, 0, 0]);
                        }
                    }
                }
                let corner = ((10 * width + 10) * 4) as usize;
                assert_eq!(&rendered[corner..corner + 4], &[0, 0, 0, 0]);
                let center = ((height / 2 * width + width / 2) * 4) as usize;
                assert!(rendered[center + 3] > 0);
                // Correctly oriented border slices join the center smoothly.
                // Using top-based source Y swaps the two border strips and
                // leaves a pronounced fold at the lower center/border seam.
                let border = crate::domain::dip_to_px(22.0, dpi);
                let at = |y| &rendered[((y * width + width / 2) * 4) as usize..][..3];
                for seam in [10 + border, height - 10 - border] {
                    let difference: u16 = at(seam - 1)
                        .iter()
                        .zip(at(seam))
                        .map(|(a, b)| a.abs_diff(*b) as u16)
                        .sum();
                    assert!(
                        difference < 32,
                        "misoriented border slice at DPI {dpi}: {difference}"
                    );
                }
                SelectObject(dc, old);
                let _ = DeleteObject(HGDIOBJ(bitmap.0));
                let _ = DeleteDC(dc);
            }
        }
    }
}
