//! Fireworks over the whole window, for whoever clicks "Made by DD" in the settings three times.

use super::*;
use std::f32::consts::TAU;

/// When each rocket leaves, in seconds. The last ones go nearly together.
const LAUNCHES: [f32; 12] = [0., 0.4, 0.75, 1.2, 1.5, 1.95, 2.3, 2.7, 3.5, 3.62, 3.74, 3.86];
/// From leaving the ground to bursting.
const CLIMB: f32 = 0.75;
/// From bursting until the sparks are out.
const GLOW: f32 = 1.8;
const SHOW: f32 = LAUNCHES[LAUNCHES.len() - 1] + CLIMB + GLOW;
const SPARKS: usize = 80;
/// A spark is drawn where it is, and fainter where it just was.
const TRAIL: usize = 5;
const NIGHT: f32 = 0.6;
const COLORS: [u32; 7] = [0xffc83d, 0xff5a5f, 0x4cc9f0, 0xb388ff, 0x6ee7a0, 0xff8a3d, 0xff7ad9];

#[derive(Default)]
pub(super) struct Fireworks {
    /// Since when, and a number that makes this show different from the last.
    show: Option<(Instant, u64)>,
}

/// From 0 to 1, always the same for the same number: a spark is not remembered, but worked out anew for each picture.
fn chance(of: u64) -> f32 {
    let mut n = of.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    n = (n ^ (n >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    n = (n ^ (n >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((n ^ (n >> 31)) >> 40) as f32 / (1u64 << 24) as f32
}

impl Fireworks {
    pub(super) fn start(&mut self, cx: &mut Context<Self>) {
        let seed = std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_millis() as u64);
        self.show = Some((Instant::now(), seed));
        cx.notify();
    }
}

fn dot(at: Point<Pixels>, wide: f32, color: Hsla, window: &mut Window) {
    window.paint_quad(fill(Bounds::centered_at(at, size(px(wide), px(wide))), color).corner_radii(px(wide / 2.)));
}

fn draw(now: f32, seed: u64, sky: Bounds<Pixels>, window: &mut Window) {
    // Darker for as long as it lasts, so that the sparks show on a light theme too.
    let night = (now / 0.3).min((SHOW - now) / 0.8).clamp(0., 1.) * NIGHT;
    window.paint_quad(fill(sky, hsla(0.65, 0.4, 0.04, night)));
    let (wide, high) = (sky.size.width.as_f32(), sky.size.height.as_f32());
    let at = |x: f32, y: f32| sky.origin + point(px(x), px(y));
    for (i, launch) in LAUNCHES.iter().enumerate() {
        let (since, own) = (now - launch, seed.wrapping_add(i as u64 * 1000));
        // Steps of the golden ratio, so that two in a row are never at the same place.
        let x = wide * (0.12 + 0.76 * (chance(seed) + i as f32 * 0.618).fract());
        let top = high * (0.16 + 0.26 * chance(own));
        let color: Hsla = rgb(COLORS[(seed as usize % COLORS.len() + i) % COLORS.len()]).into();
        if (0. ..CLIMB).contains(&since) {
            for back in 0..10 {
                let left = 1. - (since - back as f32 * 0.018).max(0.) / CLIMB;
                dot(at(x, top + (high - top) * left * left), 4. - back as f32 * 0.3, hsla(0.12, 1., 0.8, 1. - back as f32 * 0.1), window);
            }
            continue;
        }
        let since = since - CLIMB;
        if !(0. ..GLOW).contains(&since) {
            continue;
        }
        let reach = wide.min(high) * (0.24 + 0.12 * chance(own + 1));
        for spark in 0..SPARKS as u64 {
            let own = own + 10 + spark * 3;
            // Late sparks flicker.
            if since > GLOW * 0.55 && chance(own ^ ((since * 20.) as u64) << 32) < 0.4 {
                continue;
            }
            // As if on a ball, seen from the side.
            let depth = chance(own) * 2. - 1.;
            let (up, along) = (TAU * chance(own + 1)).sin_cos();
            let far = reach * (1. - depth * depth).sqrt() * (0.85 + 0.15 * chance(own + 2));
            for back in 0..TRAIL {
                let t = since - back as f32 * 0.03;
                if t < 0. {
                    break;
                }
                let (out, fainter) = (far * (1. - (-3.2 * t).exp()), 1. - back as f32 / TRAIL as f32);
                // White at first, then its own colour.
                let shade = Hsla { l: color.l + (1. - color.l) * (1. - t * 4.).max(0.), a: (1. - since / GLOW).sqrt() * fainter, ..color };
                dot(at(x + along * out, top + up * out + high * 0.07 * t * t), 4.5 * (0.5 + 0.5 * fainter), shade, window);
            }
        }
    }
}

impl Render for Fireworks {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.show.take_if(|(since, _)| since.elapsed().as_secs_f32() >= SHOW);
        let show = self.show.map(|(since, seed)| {
            window.request_animation_frame();
            // Only seen: what is below is clicked as always.
            div().id("fireworks").absolute().inset_0().overflow_hidden()
                .child(canvas(|_, _, _| (), move |sky, _, window, _| draw(since.elapsed().as_secs_f32().min(SHOW), seed, sky, window)).size_full())
                .test_support()
        });
        div().absolute().inset_0().children(show)
    }
}
