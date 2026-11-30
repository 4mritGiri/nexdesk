//! Line icons for the session window chrome, drawn with anti-aliased strokes on a 24x24 grid
//! (the same visual language as the manager's icon set), so they stay crisp at any UI scale.
use crate::ui::Canvas;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Shield,
    ShieldCheck,
    Camera,
    Files,
    Expand,
    Shrink,
    Pause,
    Play,
    Dots,
    Plus,
    Close,
    Upload,
    Download,
    Clipboard,
    Sparkle,
    PlugOff,
    Pin,
    Fit,
    ArrowDown,
    ArrowUp,
    Lock,
    Check,
    ChevronDown,
    ChevronUp,
    Trash,
}

struct Pen<'c, 'b> {
    c: &'c mut Canvas<'b>,
    ox: f32,
    oy: f32,
    k: f32,
    w: f32,
    color: u32,
}

impl Pen<'_, '_> {
    fn p(&self, x: f32, y: f32) -> (f32, f32) {
        (self.ox + x * self.k, self.oy + y * self.k)
    }
    fn line(&mut self, pts: &[(f32, f32)]) {
        let v: Vec<(f32, f32)> = pts.iter().map(|&(x, y)| self.p(x, y)).collect();
        self.c.polyline(&v, self.w, self.color);
    }
    fn circle(&mut self, x: f32, y: f32, r: f32) {
        let (cx, cy) = self.p(x, y);
        self.c.ring(cx, cy, r * self.k, self.w, self.color);
    }
    fn dot(&mut self, x: f32, y: f32, r: f32) {
        let (cx, cy) = self.p(x, y);
        self.c.ring(cx, cy, r * self.k, 0.0, self.color);
    }
    /// Rounded rectangle outline from (x0, y0) to (x1, y1) with corner radius r.
    fn rrect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) {
        let mut pts = Vec::new();
        let corners = [
            (x1 - r, y0 + r, -90.0f32),
            (x1 - r, y1 - r, 0.0),
            (x0 + r, y1 - r, 90.0),
            (x0 + r, y0 + r, 180.0),
        ];
        for (cx, cy, a0) in corners {
            for i in 0..=6 {
                let a = (a0 + 15.0 * i as f32).to_radians();
                pts.push((cx + r * a.cos(), cy + r * a.sin()));
            }
        }
        pts.push(pts[0]);
        self.line(&pts);
    }
}

/// Draw `icon` centred on (cx, cy), `size` pixels square.
pub fn draw(c: &mut Canvas, icon: Icon, cx: i32, cy: i32, size: f32, color: u32) {
    let k = size / 24.0;
    let mut p = Pen {
        c,
        ox: cx as f32 - size / 2.0,
        oy: cy as f32 - size / 2.0,
        k,
        w: (2.0 * k).max(1.2),
        color,
    };
    let shield = [
        (12.0, 22.0),
        (16.5, 19.5),
        (19.3, 16.0),
        (20.0, 12.0),
        (20.0, 5.0),
        (12.0, 2.0),
        (4.0, 5.0),
        (4.0, 12.0),
        (4.7, 16.0),
        (7.5, 19.5),
        (12.0, 22.0),
    ];
    match icon {
        Icon::Shield => p.line(&shield),
        Icon::ShieldCheck => {
            p.line(&shield);
            p.line(&[(8.8, 12.0), (11.0, 14.2), (15.4, 9.8)]);
        }
        Icon::Camera => {
            p.rrect(2.5, 7.0, 21.5, 20.0, 2.5);
            p.line(&[(8.0, 7.0), (9.5, 4.5), (14.5, 4.5), (16.0, 7.0)]);
            p.circle(12.0, 13.2, 3.4);
        }
        Icon::Files => {
            p.line(&[
                (3.0, 7.0),
                (3.0, 19.0),
                (21.0, 19.0),
                (21.0, 8.5),
                (12.0, 8.5),
                (10.0, 5.5),
                (4.0, 5.5),
                (3.0, 7.0),
            ]);
            p.line(&[(8.0, 12.5), (16.0, 12.5), (14.0, 10.8)]);
            p.line(&[(16.0, 15.5), (8.0, 15.5), (10.0, 17.2)]);
        }
        Icon::Expand => {
            p.line(&[(15.0, 3.0), (21.0, 3.0), (21.0, 9.0)]);
            p.line(&[(9.0, 21.0), (3.0, 21.0), (3.0, 15.0)]);
            p.line(&[(21.0, 3.0), (14.0, 10.0)]);
            p.line(&[(3.0, 21.0), (10.0, 14.0)]);
        }
        Icon::Shrink => {
            p.line(&[(4.0, 14.0), (10.0, 14.0), (10.0, 20.0)]);
            p.line(&[(20.0, 10.0), (14.0, 10.0), (14.0, 4.0)]);
            p.line(&[(14.0, 10.0), (21.0, 3.0)]);
            p.line(&[(3.0, 21.0), (10.0, 14.0)]);
        }
        Icon::Pause => {
            p.rrect(6.0, 4.5, 10.0, 19.5, 1.2);
            p.rrect(14.0, 4.5, 18.0, 19.5, 1.2);
        }
        Icon::Play => p.line(&[(7.0, 4.5), (19.0, 12.0), (7.0, 19.5), (7.0, 4.5)]),
        Icon::Dots => {
            for x in [5.5, 12.0, 18.5] {
                p.dot(x, 12.0, 1.7);
            }
        }
        Icon::Plus => {
            p.line(&[(12.0, 5.0), (12.0, 19.0)]);
            p.line(&[(5.0, 12.0), (19.0, 12.0)]);
        }
        Icon::Close => {
            p.line(&[(6.5, 6.5), (17.5, 17.5)]);
            p.line(&[(17.5, 6.5), (6.5, 17.5)]);
        }
        Icon::Upload => {
            p.line(&[(12.0, 15.0), (12.0, 3.5)]);
            p.line(&[(7.0, 8.5), (12.0, 3.5), (17.0, 8.5)]);
            p.line(&[(4.0, 15.0), (4.0, 20.0), (20.0, 20.0), (20.0, 15.0)]);
        }
        Icon::Download => {
            p.line(&[(12.0, 3.5), (12.0, 15.0)]);
            p.line(&[(7.0, 10.0), (12.0, 15.0), (17.0, 10.0)]);
            p.line(&[(4.0, 15.0), (4.0, 20.0), (20.0, 20.0), (20.0, 15.0)]);
        }
        Icon::Clipboard => {
            p.rrect(5.0, 4.5, 19.0, 21.0, 2.0);
            p.rrect(9.0, 2.5, 15.0, 6.5, 1.0);
            p.line(&[(9.0, 12.0), (11.0, 14.0), (15.0, 10.0)]);
        }
        Icon::Sparkle => {
            p.line(&[
                (12.0, 3.0),
                (13.6, 10.4),
                (21.0, 12.0),
                (13.6, 13.6),
                (12.0, 21.0),
                (10.4, 13.6),
                (3.0, 12.0),
                (10.4, 10.4),
                (12.0, 3.0),
            ]);
        }
        Icon::PlugOff => {
            p.line(&[(3.0, 3.0), (21.0, 21.0)]);
            p.line(&[(9.0, 2.5), (9.0, 7.0)]);
            p.line(&[(15.0, 2.5), (15.0, 7.0)]);
            p.line(&[
                (6.0, 7.0),
                (18.0, 7.0),
                (18.0, 11.0),
                (14.5, 16.0),
                (9.5, 16.0),
                (6.0, 11.0),
                (6.0, 7.0),
            ]);
            p.line(&[(12.0, 16.0), (12.0, 21.5)]);
        }
        Icon::Pin => {
            p.circle(12.0, 10.0, 3.0);
            let mut pts = Vec::new();
            for i in 0..=12 {
                let a = (150.0f32 - 20.0 * i as f32).to_radians();
                pts.push((12.0 + 7.5 * a.cos(), 10.0 - 7.5 * a.sin()));
            }
            let mut path = vec![(12.0, 21.5)];
            path.extend(pts);
            path.push((12.0, 21.5));
            p.line(&path);
        }
        Icon::ArrowDown => {
            p.line(&[(12.0, 4.0), (12.0, 20.0)]);
            p.line(&[(6.0, 14.0), (12.0, 20.0), (18.0, 14.0)]);
        }
        Icon::ArrowUp => {
            p.line(&[(12.0, 20.0), (12.0, 4.0)]);
            p.line(&[(6.0, 10.0), (12.0, 4.0), (18.0, 10.0)]);
        }
        Icon::Lock => {
            p.rrect(5.0, 11.0, 19.0, 21.0, 2.0);
            let mut arc = Vec::new();
            for i in 0..=12 {
                let a = (180.0f32 + 15.0 * i as f32).to_radians();
                arc.push((12.0 + 4.0 * a.cos(), 7.5 + 4.0 * a.sin()));
            }
            let mut path = vec![(8.0, 11.0)];
            path.extend(arc);
            path.push((16.0, 11.0));
            p.line(&path);
        }
        Icon::Check => p.line(&[(5.0, 12.5), (10.0, 17.5), (19.5, 7.0)]),
        Icon::ChevronDown => p.line(&[(6.0, 9.0), (12.0, 15.0), (18.0, 9.0)]),
        Icon::ChevronUp => p.line(&[(6.0, 15.0), (12.0, 9.0), (18.0, 15.0)]),
        Icon::Trash => {
            p.line(&[(4.0, 6.5), (20.0, 6.5)]);
            p.line(&[(9.0, 6.5), (9.5, 3.5), (14.5, 3.5), (15.0, 6.5)]);
            p.line(&[(6.0, 6.5), (7.0, 20.5), (17.0, 20.5), (18.0, 6.5)]);
            p.line(&[(10.0, 10.5), (10.0, 16.5)]);
            p.line(&[(14.0, 10.5), (14.0, 16.5)]);
        }
        Icon::Fit => {
            p.rrect(3.0, 5.0, 21.0, 19.0, 2.0);
            p.rrect(8.0, 9.0, 16.0, 15.0, 1.0);
        }
    }
}
