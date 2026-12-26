//! The music player as a CD jewel case. Press play and the lid swings open on a spinning disc; stop and it shuts.
//! Each track has its own cover, and "back" turns the case over to the track list.
//!
//! There are two of them: `case` sits on a panel with buttons under it, and `jewel` is the case alone, where the
//! case is the player. Click it to open and play, click the disc to stop, the page in the lid for the next track,
//! and the hinge to turn it over and choose from the track list. The wheel sets the volume.
//!
//! It is the music widget underneath (same controls, same following of the timer), drawn in 3D by `cstlo-prism`
//! from the case model in `assets/` with artwork painted in [`crate::case_art`].
use crate::case_art::{self, Sleeve};
use crate::frame::{ACCENT, BODY_ID, BUTTON, Body, CLOSE_ID, DIM, Io, PANEL, Painter, TEXT, WARM, with_alpha};
use crate::music::{self, MusicBody};
use cstlo::render::Framebuffer;
use cstlo_audio::Music;
use cstlo_prism::{Light, Material, Mesh, Node, Quat, Renderer, Scene, Sky, Texture, Vec3, v3};
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use std::sync::Arc;
use vexlo::{input::Input, overlay::Image, settings::Settings};

const MODEL_THIN: &str = include_str!("../assets/psx_case_NTSC.obj");
const MODEL_THICK: &str = include_str!("../assets/psx_case_PAL.obj");

const W: f32 = 360.0;
const H: f32 = 358.0;
/// Where the picture of the case goes: left, top, width, height.
const VIEW: (f32, f32, f32, f32) = (10.0, 10.0, 340.0, 226.0);
/// The case on its own: the window, which the picture fills.
const BARE: (f32, f32) = (360.0, 240.0);
/// How far the camera sees from top to bottom.
const FOV: f32 = 30.0 * std::f32::consts::PI / 180.0;
/// Where the lid turns.
const HINGE: Vec3 = v3(-29.8, 0.0, 0.0);
/// The colour the picture is rendered against; pixels left at exactly this are made see-through.
const KEY: [f32; 3] = [0.07, 0.08, 0.12];
const OPEN_ANGLE: f32 = 2.6;

pub const PICTURE: u32 = BODY_ID + 7;
pub const FLIP: u32 = BODY_ID + 8;
/// Regions of the case on its own: the hinge, the disc, the page in the lid, the back, and a track on the back.
pub const SPINE: u32 = BODY_ID + 9;
pub const DISC: u32 = BODY_ID + 10;
pub const BOOKLET: u32 = BODY_ID + 11;
pub const BACK_FACE: u32 = BODY_ID + 12;
pub const TRACK: u32 = BODY_ID + 13;
const T_THICK: u32 = 103;
const T_PREV: u32 = 104;
const T_FLIP: u32 = 105;
const T_LOUDER: u32 = 106;
const T_QUIETER: u32 = 107;
const T_MORE: u32 = 108;
const T_LESS: u32 = 109;

/// The meshes of one case, by part.
struct Parts {
    lid: Mesh,
    page: Mesh,
    back: Mesh,
    tray: Mesh,
    disc_back: Mesh,
    disc: Mesh,
    /// Middle of the disc, which it spins about.
    hub: Vec3,
}

/// Split the model by its `o` objects (all of them share one list of points).
fn load_parts(text: &str) -> Result<Parts, String> {
    let points: String = text.lines().filter(|l| l.starts_with("v ") || l.starts_with("vt ") || l.starts_with("vn ")).flat_map(|l| [l, "\n"]).collect();
    let mut objects: Vec<(&str, String)> = vec![];
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("o ") {
            objects.push((name.trim(), points.clone()));
        } else if line.starts_with("f ") {
            let (_, body) = objects.last_mut().ok_or("a face before any object")?;
            body.push_str(line);
            body.push('\n');
        }
    }
    let part = |end: &str| -> Result<Mesh, String> {
        let (_, body) = objects.iter().find(|o| o.0.ends_with(end)).ok_or_else(|| format!("the model has no '{end}'"))?;
        Mesh::from_obj(body)
    };
    let disc = part("disc_front")?;
    let (low, high) = disc.bounds();
    let hub = v3((low.x + high.x) * 0.5, (low.y + high.y) * 0.5, 0.0);
    Ok(Parts { lid: part("case_front")?, page: part("case_promo")?, back: part("case_back")?, tray: part("case_inner")?, disc_back: part("disc_back")?, disc, hub })
}

struct Art {
    cover: Arc<Texture>,
    inside: Arc<Texture>,
    back: Arc<Texture>,
    disc: Arc<Texture>,
}

/// Where the moving parts are.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Motion {
    /// 0 shut, 1 open.
    pub open: f32,
    /// The disc's turn, in radians, and how fast it is going (0..1).
    pub spin: f32,
    pub speed: f32,
    /// 0 front, 1 back.
    pub flip: f32,
}

/// How the whole case and its lid are placed for a given opening and turning.
struct Stance {
    turn: Quat,
    centre: Vec3,
    /// The camera's distance.
    far: f32,
    swing: Quat,
    about_hinge: Vec3,
}

fn stance(open: f32, flip: f32) -> Stance {
    // the whole case: tipped back a little, and turned over to show the back
    let turn = Quat::euler(0.16 - 0.32 * open * 0.5 + std::f32::consts::PI * flip, -0.22, 0.0);
    // keeps the thing in the middle of the view as the lid swings out to the left
    let centre = v3(29.0 * open, 0.0, 0.0);
    let swing = Quat::axis_angle(Vec3::Y, -OPEN_ANGLE * open);
    Stance { turn, centre, far: 138.0 + 66.0 * open, swing, about_hinge: HINGE - swing.rotate(HINGE) }
}

/// A box on the screen: left, top, right, bottom.
type Area = [f32; 4];

impl Stance {
    /// Where a point of the model lands in a picture placed at `view`.
    fn screen(&self, p: Vec3, view: (f32, f32, f32, f32)) -> (f32, f32) {
        let w = self.turn.rotate(p + self.centre);
        let scale = view.3 * 0.5 / (FOV * 0.5).tan() / (self.far - w.z);
        (view.0 + view.2 * 0.5 + w.x * scale, view.1 + view.3 * 0.5 - w.y * scale)
    }

    fn area(&self, points: impl IntoIterator<Item = Vec3>, view: (f32, f32, f32, f32)) -> Area {
        points.into_iter().map(|p| self.screen(p, view)).fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |a, (x, y)| {
            [a[0].min(x), a[1].min(y), a[2].max(x), a[3].max(y)]
        })
    }
}

fn corners(mesh: &Mesh) -> [Vec3; 8] {
    let (l, h) = mesh.bounds();
    std::array::from_fn(|i| v3(if i & 1 == 0 { l.x } else { h.x }, if i & 2 == 0 { l.y } else { h.y }, if i & 4 == 0 { l.z } else { h.z }))
}

pub struct CaseBody {
    pub player: MusicBody,
    /// The case on its own, with no panel: it is the player.
    pub bare: bool,
    pointer: Option<(f32, f32)>,
    /// A passing word under the case, and the seconds it has left.
    toast: Option<(String, f32)>,
    wheel_left: f32,
    unsaved: bool,
    pub thick: bool,
    pub show_back: bool,
    pub motion: Motion,
    /// The disc in the case; a new one goes in while the lid is shut.
    pub loaded: usize,
    /// What is printed for it, and a count of the times that has changed.
    sleeve: Sleeve,
    printed: u32,
    /// How far the track list on the back has been wheeled from the current one.
    scroll: isize,
    /// The file last announced.
    announced: usize,
    parts: Option<Parts>,
    art: Option<(Sleeve, Art)>,
    tray_art: Option<Arc<Texture>>,
    renderer: Renderer,
    frame: Framebuffer,
    drawn: Option<(Pose, Vec<u8>)>,
}

type Pose = (u32, bool, i32, i32, i32);

fn towards(value: &mut f32, goal: f32, step: f32) {
    *value += (goal - *value).clamp(-step, step);
}

impl CaseBody {
    pub fn new(music: Music) -> CaseBody {
        CaseBody {
            player: MusicBody::new(music),
            bare: false,
            pointer: None,
            toast: None,
            wheel_left: 0.0,
            unsaved: false,
            thick: false,
            show_back: false,
            motion: Motion::default(),
            loaded: 0,
            sleeve: Sleeve::Builtin(0),
            printed: 0,
            scroll: 0,
            announced: 0,
            parts: None,
            art: None,
            tray_art: None,
            renderer: Renderer::default(),
            // twice the size each way, and averaged down here so that the edges stay clean on any desktop
            frame: Framebuffer::new(VIEW.2 as usize * 2, VIEW.3 as usize * 2),
            drawn: None,
        }
    }

    /// The case with nothing around it.
    pub fn bare(music: Music) -> CaseBody {
        let frame = Framebuffer::new(BARE.0 as usize * 2, BARE.1 as usize * 2);
        CaseBody { bare: true, frame, ..CaseBody::new(music) }
    }

    fn view(&self) -> (f32, f32, f32, f32) {
        if self.bare { (0.0, 0.0, BARE.0, BARE.1) } else { VIEW }
    }

    /// The opening and turning (eased), disc angle included, that a pose stands for.
    fn eased(pose: Pose) -> (f32, f32, f32) {
        let smooth = |x: f32| x * x * (3.0 - 2.0 * x);
        (smooth(pose.2 as f32 / 40.0), pose.3 as f32 / 4.2, smooth(pose.4 as f32 / 30.0))
    }

    pub fn animate(&mut self, dt: f32) {
        let disc = self.player.disc_number();
        let changing = self.loaded != disc;
        let open = self.player.on && !changing && !self.show_back;
        let m = &mut self.motion;
        towards(&mut m.open, if open { 1.0 } else { 0.0 }, dt * 2.2);
        if changing && m.open <= 0.0 {
            self.loaded = disc;
        }
        if !self.show_back {
            self.scroll = 0;
        }
        towards(&mut m.speed, if self.player.on { 1.0 } else { 0.0 }, dt * 0.8);
        m.spin = (m.spin + dt * 3.6 * m.speed) % std::f32::consts::TAU;
        towards(&mut m.flip, if self.show_back && m.open <= 0.0 { 1.0 } else { 0.0 }, dt * 2.0);
    }

    /// Print what is on now, unless the case still holds the disc before it.
    fn refresh_sleeve(&mut self) {
        if self.loaded == self.player.disc_number() {
            let now = self.player.sleeve(self.scroll);
            if now != self.sleeve {
                self.sleeve = now;
                self.printed += 1;
            }
        }
    }

    fn pose(&self) -> Pose {
        let m = self.motion;
        // the disc is redrawn in steps (15 a second at full speed)
        (self.printed, self.thick, (m.open * 40.0).round() as i32, (m.spin * 4.2).round() as i32, (m.flip * 30.0).round() as i32)
    }

    fn scene(&mut self, pose: Pose) -> Result<Scene, String> {
        let (_, thick, ..) = pose;
        if self.parts.is_none() {
            self.parts = Some(load_parts(if thick { MODEL_THICK } else { MODEL_THIN })?);
        }
        if self.art.as_ref().is_none_or(|a| a.0 != self.sleeve) {
            let (cover, inside, back, disc) = match &self.sleeve {
                Sleeve::Builtin(t) => (case_art::cover(*t), case_art::inside(*t, self.bare), case_art::back(*t), case_art::disc(*t)),
                Sleeve::File(f) => (case_art::file_cover(f), case_art::file_inside(f, self.bare), case_art::file_back(f), case_art::file_disc(f)),
            };
            let art = Art { cover: Arc::new(cover), inside: Arc::new(inside), back: Arc::new(back), disc: Arc::new(disc) };
            self.art = Some((self.sleeve.clone(), art));
        }
        let tray = self.tray_art.get_or_insert_with(|| Arc::new(case_art::tray())).clone();
        let (Some(parts), Some((_, art))) = (&self.parts, &self.art) else { return Err("nothing to draw".into()) };
        let (open, spin, flip) = Self::eased(pose);
        let Stance { turn, centre, far, swing, about_hinge } = stance(open, flip);

        let mut s = Scene::default();
        s.sky = Sky { zenith: KEY, horizon: KEY, ground: KEY, sun: v3(0.0, -1.0, 0.0) };
        s.ambient = [0.82, 0.82, 0.86];
        s.lights.push(Light::Directional { dir: v3(0.5, -0.5, -0.75), color: [0.32, 0.31, 0.3] });
        let plain = |t: &Arc<Texture>| Material { color: [1.0; 3], texture: Some(t.clone()), ..Default::default() };
        let glossy = |t: &Arc<Texture>| Material { shininess: 40.0, specular: 0.35, ..plain(t) };

        let mut add = |name: &str, mesh: &Mesh, material: Material, pos: Vec3, rot: Quat| {
            let (mesh, material) = (s.add_mesh(mesh.clone()), s.add_material(material));
            s.add_node(Node::new(name, mesh, material).at(turn.rotate(pos + centre)).rotated(turn * rot));
        };
        let still = Quat::IDENTITY;
        add("back", &parts.back, glossy(&art.back), Vec3::ZERO, still);
        add("tray", &parts.tray, plain(&tray), Vec3::ZERO, still);
        // the disc spins about its own middle
        let spun = Quat::axis_angle(Vec3::Z, -spin);
        let about_hub = parts.hub - spun.rotate(parts.hub);
        add("disc", &parts.disc, glossy(&art.disc), about_hub, spun);
        add("disc-back", &parts.disc_back, plain(&tray), about_hub, spun);
        // the lid and its page swing on the hinge at the left edge
        add("lid", &parts.lid, glossy(&art.cover), about_hinge, swing);
        add("page", &parts.page, plain(&art.inside), about_hinge, swing);

        s.camera.pos = v3(0.0, 0.0, far);
        s.camera.fov = FOV;
        s.camera.far = 1000.0;
        Ok(s)
    }

    /// The picture of the case as straight-alpha RGBA, drawn again only when something has moved.
    pub fn picture(&mut self) -> Option<&[u8]> {
        self.refresh_sleeve();
        let pose = self.pose();
        if self.drawn.as_ref().is_none_or(|d| d.0 != pose) {
            let scene = self.scene(pose).ok()?;
            self.renderer.render(&scene, &mut self.frame);
            let empty = self.frame.get(0, 0);
            let (_, _, w, h) = self.view();
            let (w, h) = (w as usize, h as usize);
            let big = self.frame.pixels();
            let mut rgba = vec![0u8; w * h * 4];
            for (i, out) in rgba.chunks_exact_mut(4).enumerate() {
                let at = (i / w) * 2 * (w * 2) + (i % w) * 2;
                let (mut sum, mut n) = ([0u32; 3], 0);
                for p in [at, at + 1, at + w * 2, at + w * 2 + 1].map(|j| big[j]) {
                    if (p.0, p.1, p.2) != (empty.0, empty.1, empty.2) {
                        sum = [sum[0] + p.0 as u32, sum[1] + p.1 as u32, sum[2] + p.2 as u32];
                        n += 1;
                    }
                }
                if n > 0 {
                    out.copy_from_slice(&[(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8, (n * 255 / 4) as u8]);
                }
            }
            self.drawn = Some((pose, rgba));
        }
        self.drawn.as_ref().map(|d| d.1.as_slice())
    }
}

impl CaseBody {
    /// The clickable parts of the case on its own as it stands now (later ones lie on top), and the box around all
    /// of it.
    fn regions(&self) -> (Vec<(u32, Area)>, Area) {
        let Some(parts) = &self.parts else { return (vec![], [0.0; 4]) };
        let view = self.view();
        let (open, _, flip) = Self::eased(self.pose());
        let st = stance(open, flip);
        let swung = corners(&parts.lid).map(|p| st.about_hinge + st.swing.rotate(p));
        let whole = st.area(corners(&parts.back).into_iter().chain(swung), view);
        let [l, t, r, b] = whole;
        let mut out = vec![];
        if self.motion.flip > 0.5 {
            out.push((BACK_FACE, whole));
            // the rows of the track list, placed as they are painted on the back (see `case_art::back`)
            let (low, high) = parts.back.bounds();
            let y = |row: f32| high.y - (high.y - low.y) * row / 512.0;
            for i in 0..self.player.rows() {
                let top = 122.0 + 76.0 * i as f32;
                let points = [v3(low.x, y(top), low.z), v3(high.x, y(top), low.z), v3(low.x, y(top + 76.0), low.z), v3(high.x, y(top + 76.0), low.z)];
                out.push((TRACK + i as u32, st.area(points, view)));
            }
        } else if self.motion.open > 0.5 {
            let disc = st.area(corners(&parts.disc), view);
            let booklet = st.area(swung, view);
            let hinge = st.screen(HINGE, view).0;
            out.push((BOOKLET, [booklet[0], booklet[1], hinge, booklet[3]]));
            out.push((DISC, [hinge, disc[1], r, disc[3]]));
            out.push((SPINE, [hinge - 12.0, t, hinge + 12.0, b]));
        } else {
            out.push((PICTURE, whole));
            out.push((SPINE, [l, t, l + (r - l) * 0.14, b]));
        }
        (out, whole)
    }

    fn hint(&self, id: u32) -> Option<String> {
        let play = match (self.player.on, self.player.is_own()) {
            (false, _) => "play",
            (true, false) => "stop",
            (true, true) => "pause",
        };
        Some(match id {
            PICTURE | DISC => play.into(),
            SPINE => if self.show_back { "front".into() } else { "track list".into() },
            BOOKLET => "next track".into(),
            BACK_FACE => "front".into(),
            id if (TRACK..TRACK + self.player.rows() as u32).contains(&id) => format!("play {}", self.player.row_name((id - TRACK) as usize, self.scroll)),
            CLOSE_ID => "close".into(),
            _ => return None,
        })
    }

    fn draw_bare(&self, p: &mut Painter) {
        let s = p.s;
        let (regions, whole) = self.regions();
        for &(id, [l, t, r, b]) in &regions {
            p.ov.hit(id, (l * s, t * s), ((r - l) * s, (b - t) * s));
        }
        // a word under the case: what just changed, or what a click here would do
        // the close mark sits on the case itself, and only while the pointer is over the window
        let close = ((whole[2] - 20.0).min(BARE.0 - 20.0), (whole[1] + 3.0).max(2.0));
        // worked out afresh each time, since the case moves under a pointer that is holding still
        let under = self.pointer.and_then(|(x, y)| {
            let on = |a: &Area| x >= a[0] && x < a[2] && y >= a[1] && y < a[3];
            if on(&[close.0, close.1, close.0 + 16.0, close.1 + 16.0]) {
                return Some(CLOSE_ID);
            }
            regions.iter().rev().find(|r| on(&r.1)).map(|r| r.0)
        });
        let word = if self.player.hovering { Some("drop to play".to_string()) } else { None };
        let word = word
            .or_else(|| self.toast.as_ref().map(|t| t.0.clone()))
            .or_else(|| self.player.notice.map(|n| n.0.to_string()))
            .or_else(|| under.and_then(|id| self.hint(id)));
        if let Some(word) = word {
            let word = music::fit(p, &word, 13.0, BARE.0 - 30.0);
            let w = p.dyn_width(&word, 13.0) + 20.0;
            p.rect((BARE.0 - w) * 0.5, BARE.1 - 22.0, w, 20.0, 10.0, PANEL);
            p.dyn_centered(BARE.0 * 0.5, BARE.1 - 20.0, &word, 13.0, TEXT);
        }
        if self.pointer.is_some() {
            let (x, y) = close;
            p.rect(x, y, 16.0, 16.0, 8.0, PANEL);
            let tw = p.text_width("x", 13.0);
            p.text(x + (16.0 - tw) * 0.5, y - 1.0, "x", 13.0, TEXT);
            p.ov.hit(CLOSE_ID, (x * s, y * s), (16.0 * s, 16.0 * s));
        }
    }

    fn wheel_list(&mut self, by: isize) {
        self.scroll = self.player.scroll_list(self.scroll, by);
    }

    fn say(&mut self, word: String) {
        self.toast = Some((word, 1.6));
    }

    /// The name of a new file, once it is known.
    fn announce(&mut self) {
        let disc = self.player.disc_number();
        if !self.player.is_own() {
            self.announced = disc;
        } else if disc != self.announced && self.player.known() {
            self.announced = disc;
            let title = self.player.title();
            let word = match self.player.artist() {
                Some(artist) => format!("{artist} - {title}"),
                None => title,
            };
            self.toast = Some((word, 3.0));
        }
    }
}

impl Body for CaseBody {
    fn name(&self) -> &'static str {
        if self.bare { "jewel" } else { "case" }
    }

    fn size(&self) -> (u32, u32) {
        if self.bare { (BARE.0 as u32, BARE.1 as u32) } else { (W as u32, H as u32) }
    }

    fn default_pos(&self) -> (i32, i32) {
        (330, 330)
    }

    fn bare(&self) -> bool {
        self.bare
    }

    fn draggable(&self, id: u32) -> bool {
        self.bare && id != CLOSE_ID
    }

    fn pointer(&mut self, pos: Option<(f32, f32)>) {
        self.pointer = pos;
    }

    fn press(&mut self, pos: (f32, f32)) {
        self.player.press(pos);
    }

    fn key(&mut self, key: KeyEvent, io: &mut Io) -> bool {
        // the list on the back is moved with the arrows too
        if self.show_back && self.player.is_own() && matches!(key.code, KeyCode::Up | KeyCode::Down) {
            self.wheel_list(if key.code == KeyCode::Up { -1 } else { 1 });
            return true;
        }
        let used = self.player.key(key, io);
        if used && matches!(key.code, KeyCode::Up | KeyCode::Down) {
            self.say(format!("volume {}%", self.player.volume as u32 * 10));
        }
        used
    }

    fn input(&mut self, input: &Input, io: &mut Io) {
        self.player.input(input, io);
    }

    fn wheel(&mut self, dy: f32) {
        // on the back of your own music the wheel moves through the list
        let list = self.show_back && self.player.is_own();
        if !self.bare && !list {
            return;
        }
        // a wheel notch comes as one big jump and counts once, however many pixels it is called; a trackpad's
        // small movements are added up until they make a step
        self.wheel_left = if dy.abs() >= 30.0 { 60.0 * dy.signum() } else { self.wheel_left + dy };
        if self.wheel_left.abs() < 60.0 {
            return;
        }
        let down = self.wheel_left > 0.0;
        self.wheel_left = 0.0;
        if list {
            self.wheel_list(if down { 1 } else { -1 });
            return;
        }
        let id = if down { music::VOL_DOWN } else { music::VOL_UP };
        let mut io = Io { now: crate::clock::Now::local(), out: vec![] };
        self.player.click(id, &mut io);
        self.say(format!("volume {}%", self.player.volume as u32 * 10));
        self.unsaved = true;
    }

    fn take_unsaved(&mut self) -> bool {
        let player = self.player.take_unsaved();
        std::mem::take(&mut self.unsaved) || player
    }

    fn tick(&mut self, dt: f32, io: &mut Io) {
        self.player.tick(dt, io);
        self.announce();
        self.animate(dt.min(0.1));
        if let Some(t) = &mut self.toast {
            t.1 -= dt;
            if t.1 <= 0.0 {
                self.toast = None;
            }
        }
    }

    fn draw(&mut self, p: &mut Painter) {
        let s = p.s;
        let view = self.view();
        let (w, h) = (view.2 as u32, view.3 as u32);
        if let Some(rgba) = self.picture().map(<[u8]>::to_vec) {
            p.ov.stream("case", Image { width: w, height: h, rgba }, (view.0 * s, view.1 * s), (view.2 * s, view.3 * s), [1.0; 4]);
        }
        if self.bare {
            self.draw_bare(p);
            return;
        }
        p.ov.hit(PICTURE, (VIEW.0 * s, VIEW.1 * s), (VIEW.2 * s, (VIEW.3 - 4.0) * s));
        let own = self.player.is_own();
        let status = if self.player.hovering { "drop to play" } else { self.player.status() };
        let sw = p.dyn_width(status, 13.0);
        let title = match self.player.artist() {
            Some(artist) => format!("{artist} - {}", self.player.title()),
            None => self.player.title(),
        };
        let title = music::fit(p, &title, 18.0, W - 48.0 - sw);
        p.dyn_text(18.0, if own { 242.0 } else { 240.0 }, &title, if own { 18.0 } else { 20.0 }, TEXT);
        p.dyn_text(W - 18.0 - sw, 244.0, status, 13.0, DIM);
        p.button(music::PREV, 14.0, 266.0, 66.0, 28.0, "Prev", BUTTON);
        let play = match (self.player.on, own) {
            (false, _) => "Play",
            (true, false) => "Stop",
            (true, true) => "Pause",
        };
        p.button(music::PLAY, 86.0, 266.0, 112.0, 28.0, play, with_alpha(if self.player.on { WARM } else { ACCENT }, 0.7));
        p.button(music::NEXT, 204.0, 266.0, 66.0, 28.0, "Next", BUTTON);
        p.button(FLIP, 276.0, 266.0, 70.0, 28.0, if self.show_back { "Front" } else { "Back" }, BUTTON);
        let volume = format!("vol {}%", self.player.volume as u32 * 10);
        let energy = format!("energy {}", self.player.energy);
        let mut pairs = vec![(14.0, volume, music::VOL_DOWN, music::VOL_UP)];
        if !own {
            pairs.push((186.0, energy, music::LESS, music::MORE));
        }
        for (x, label, down, up) in pairs {
            p.button(down, x, 300.0, 28.0, 22.0, "-", BUTTON);
            p.dyn_centered(x + 80.0, 302.0, &label, 13.0, DIM);
            p.button(up, x + 132.0, 300.0, 28.0, 22.0, "+", BUTTON);
        }
        if own {
            self.player.draw_place(p, 186.0, 303.0, 160.0);
            let shuffle = if self.player.shuffle { "Mix: on" } else { "Mix: off" };
            let repeat = match self.player.repeat {
                crate::playlist::Repeat::All => "Loop: all",
                crate::playlist::Repeat::One => "Loop: one",
                crate::playlist::Repeat::Off => "Loop: off",
            };
            for (i, (id, label)) in [(music::OPEN, "Open..."), (music::SHUFFLE, shuffle), (music::REPEAT, repeat), (music::SOUNDTRACK, "Soundtrack")].into_iter().enumerate() {
                p.button(id, 14.0 + i as f32 * 84.0, 328.0, 80.0, 22.0, label, BUTTON);
            }
        } else {
            p.button(music::OPEN, 14.0, 328.0, W - 28.0, 22.0, "Open your music...", BUTTON);
        }
    }

    fn click(&mut self, id: u32, io: &mut Io) {
        match id {
            PICTURE | DISC => {
                self.player.click(music::PLAY, io);
                if self.bare && self.player.on && !self.player.can_sound() {
                    self.say(self.player.status().into());
                }
            }
            FLIP | SPINE => self.show_back = !self.show_back,
            BOOKLET => self.player.click(music::NEXT, io),
            BACK_FACE => self.show_back = false,
            id if (TRACK..TRACK + self.player.rows() as u32).contains(&id) => {
                self.player.pick_row((id - TRACK) as usize, self.scroll);
                self.show_back = false;
            }
            // the panel's own clicks do nothing
            id if id >= BODY_ID => self.player.click(id, io),
            _ => return,
        }
        if id == PICTURE || id == DISC || id == music::PLAY {
            self.show_back = false;
        }
    }

    fn heard(&mut self, kind: &str, text: &str, io: &mut Io) {
        self.player.heard(kind, text, io);
    }

    fn tray_items(&self) -> Vec<(u32, String)> {
        let mut items = self.player.tray_items();
        items.push((T_THICK, format!("Case: {}", if self.thick { "thick" } else { "thin" })));
        if self.bare {
            let more = [(T_PREV, "Previous track"), (T_FLIP, "Turn the case over"), (T_LOUDER, "Louder"), (T_QUIETER, "Quieter")];
            items.extend(more.map(|(id, label)| (id, label.to_string())));
            // "energy" is how many layers of a built-in track are heard
            if !self.player.is_own() {
                items.extend([(T_MORE, "More energy".to_string()), (T_LESS, "Less energy".to_string())]);
            }
        }
        items
    }

    fn tray_selected(&mut self, id: u32, io: &mut Io) {
        match id {
            T_THICK => {
                self.thick = !self.thick;
                self.parts = None;
                self.drawn = None;
            }
            T_PREV => self.player.click(music::PREV, io),
            T_FLIP => self.show_back = !self.show_back,
            T_LOUDER => self.player.click(music::VOL_UP, io),
            T_QUIETER => self.player.click(music::VOL_DOWN, io),
            T_MORE => self.player.click(music::MORE, io),
            T_LESS => self.player.click(music::LESS, io),
            _ => self.player.tray_selected(id, io),
        }
    }

    fn load(&mut self, s: &Settings) {
        self.player.load(s);
        self.loaded = self.player.disc_number();
        self.thick = s.get_bool("thick").unwrap_or(false);
    }

    fn store(&self, s: &mut Settings) {
        self.player.store(s);
        s.set("thick", self.thick);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::{WidgetApp, test_support::*};
    use vexlo::app::App;

    #[test]
    fn both_models_split_into_their_six_parts() {
        for text in [MODEL_THIN, MODEL_THICK] {
            let p = load_parts(text).unwrap();
            for m in [&p.lid, &p.page, &p.back, &p.tray, &p.disc_back, &p.disc] {
                assert!(m.triangle_count() > 50);
            }
            assert!(p.hub.x > 1.0 && p.hub.x < 4.0 && p.hub.y.abs() < 1.0, "{:?}", p.hub);
        }
        assert!(load_parts("v 0 0 0\n").is_err());
    }

    #[test]
    fn play_opens_the_lid_a_new_track_shuts_it_first_and_stop_closes_it() {
        let mut b = CaseBody::new(Music::silent());
        let mut io = Io { now: crate::clock::Now::local(), out: vec![] };
        let run = |b: &mut CaseBody, s: f32| (0..(s * 20.0) as u32).for_each(|_| b.animate(0.05));
        b.click(PICTURE, &mut io);
        run(&mut b, 1.0);
        assert!(b.motion.open >= 1.0 && b.motion.speed > 0.7 && b.motion.spin != 0.0);
        b.click(music::NEXT, &mut io);
        run(&mut b, 0.25);
        assert_eq!(b.loaded, 0, "still shutting");
        run(&mut b, 1.5);
        assert_eq!((b.loaded, b.motion.open), (1, 1.0));
        b.click(FLIP, &mut io);
        run(&mut b, 1.5);
        assert_eq!((b.motion.open, b.motion.flip), (0.0, 1.0), "the back shows with the lid shut");
        b.click(music::PLAY, &mut io); // stops
        run(&mut b, 3.0);
        assert_eq!((b.motion.open, b.motion.speed, b.motion.flip), (0.0, 0.0, 0.0));
    }

    #[test]
    fn the_picture_is_see_through_around_the_case_redrawn_only_when_it_moves_and_clickable() {
        let mut b = CaseBody::new(Music::silent());
        let first = b.picture().unwrap().to_vec();
        assert_eq!(first.len(), VIEW.2 as usize * VIEW.3 as usize * 4);
        assert_eq!(first[3], 0, "the corner is empty");
        let solid = first.chunks(4).filter(|p| p[3] == 255).count();
        assert!(solid > 15_000, "{solid}");
        b.animate(0.05);
        assert_eq!(b.picture().unwrap(), first, "at rest nothing changes");
        (b.player.track, b.loaded) = (3, 3);
        assert_ne!(b.picture().unwrap(), first, "another track has another cover");
        let mut a = WidgetApp::new(Box::new(b), 1.0, Settings::in_memory(), None);
        let (_, shared) = frame_of(&mut a);
        assert_eq!(click_at(&shared, (180.0, 100.0)), Some(PICTURE));
        assert_eq!(click_at(&shared, (140.0, 280.0)), Some(music::PLAY));
        assert_eq!(click_at(&shared, (300.0, 280.0)), Some(FLIP));
    }

    fn run(b: &mut CaseBody, s: f32) {
        (0..(s * 20.0) as u32).for_each(|_| b.animate(0.05));
        b.picture();
    }

    fn middle(b: &CaseBody, id: u32) -> (f32, f32) {
        let [l, t, r, bottom] = b.regions().0.iter().find(|r| r.0 == id).unwrap_or_else(|| panic!("no region {id}")).1;
        ((l + r) * 0.5, (t + bottom) * 0.5)
    }

    #[test]
    fn the_case_on_its_own_has_no_panel_and_its_parts_are_the_controls() {
        let mut b = CaseBody::bare(Music::silent());
        let mut io = Io { now: crate::clock::Now::local(), out: vec![] };
        assert_eq!((b.name(), b.size()), ("jewel", (360, 240)));
        run(&mut b, 0.1);
        let ids = |b: &CaseBody| b.regions().0.iter().map(|r| r.0).collect::<Vec<_>>();
        assert_eq!(ids(&b), [PICTURE, SPINE]);
        b.click(PICTURE, &mut io);
        run(&mut b, 1.5);
        assert!(b.player.on && b.motion.open == 1.0);
        assert_eq!(ids(&b), [BOOKLET, DISC, SPINE]);
        b.click(BOOKLET, &mut io);
        run(&mut b, 2.0);
        assert_eq!((b.loaded, b.motion.open), (1, 1.0), "the page gives the next track");
        b.click(SPINE, &mut io);
        run(&mut b, 2.0);
        assert_eq!(b.motion.flip, 1.0);
        assert_eq!(ids(&b), [BACK_FACE, TRACK, TRACK + 1, TRACK + 2, TRACK + 3]);
        let rows: Vec<f32> = (0..4).map(|i| middle(&b, TRACK + i).1).collect();
        assert!(rows.windows(2).all(|w| w[1] > w[0] + 20.0), "{rows:?}");
        b.click(TRACK + 3, &mut io);
        run(&mut b, 3.0);
        assert_eq!((b.loaded, b.motion.open, b.motion.flip), (3, 1.0, 0.0));
        b.click(DISC, &mut io);
        run(&mut b, 3.0);
        assert!(!b.player.on && b.motion.open == 0.0);
    }

    #[test]
    fn the_regions_lie_on_the_picture_and_the_frame_adds_nothing_around_it() {
        for open in [0.0, 1.0] {
            let mut b = CaseBody::bare(Music::silent());
            b.motion.open = open;
            let rgba = b.picture().unwrap().to_vec();
            let seen = (0..360 * 240).filter(|i| rgba[i * 4 + 3] > 0).fold([999.0f32, 999.0, 0.0, 0.0], |a, i| {
                let (x, y) = ((i % 360) as f32, (i / 360) as f32);
                [a[0].min(x), a[1].min(y), a[2].max(x), a[3].max(y)]
            });
            let whole = b.regions().1;
            for k in 0..4 {
                assert!((seen[k] - whole[k]).abs() < 9.0, "open {open}: drawn {seen:?}, worked out {whole:?}");
            }
        }
        let mut b = CaseBody::bare(Music::silent());
        b.picture();
        let spot = middle(&b, PICTURE);
        let mut a = WidgetApp::new(Box::new(b), 1.0, Settings::in_memory(), None);
        let (sprites, shared) = frame_of(&mut a);
        assert_eq!(sprites.len(), 1, "only the case: no panel, no close mark until the pointer is there");
        assert_eq!(click_at(&shared, spot), Some(PICTURE));
        assert_eq!(click_at(&shared, (4.0, 4.0)), None, "beside the case is nothing");
        a.pointer_moved(Some(spot));
        let (sprites, _) = frame_of(&mut a);
        assert!(sprites.len() > 1, "a hint and the close mark");
        a.pointer_moved(None);
        assert_eq!(frame_of(&mut a).0.len(), 1);
    }

    #[test]
    fn the_wheel_sets_the_volume_of_the_case_on_its_own() {
        let mut b = CaseBody::bare(Music::silent());
        b.wheel(108.0);
        assert_eq!((b.player.volume, b.take_unsaved(), b.take_unsaved()), (5, true, false), "one notch, one step");
        for _ in 0..2 {
            b.wheel(-25.0);
        }
        assert_eq!(b.player.volume, 5, "not a whole step yet");
        b.wheel(-25.0);
        assert_eq!(b.player.volume, 6);
    }

    use crate::music::tests::{folder, run_until};

    #[test]
    fn your_own_music_gets_its_cover_is_announced_and_is_listed_on_the_back() {
        let files = [("tagged.mp3", "1.mp3"), ("two.flac", "2.flac"), ("two.mp3", "3.mp3"), ("two.m4a", "4.m4a"), ("two.flac", "5.flac"), ("two.flac", "6.flac")];
        let d = folder("case", &files);
        let music = Music::from_engine(cstlo_audio::Engine::new(8000));
        let mut b = CaseBody::bare(music.clone());
        let mut io = Io { now: crate::clock::Now::local(), out: vec![] };
        let built_in = b.picture().unwrap().to_vec();
        b.player.open(std::slice::from_ref(&d));
        run_until(&mut b.player, &music, "the tags", |p| p.known());
        b.tick(0.05, &mut io);
        assert_eq!(b.toast.as_ref().map(|t| t.0.as_str()), Some("The Tones - Night Drive"));
        run(&mut b, 3.0);
        assert!(b.motion.open == 1.0 && b.loaded == b.player.disc_number());
        let Sleeve::File(sleeve) = b.sleeve.clone() else { panic!("a file's sleeve") };
        assert!(sleeve.picture.is_some(), "the picture in the file");
        assert_eq!((sleeve.number, sleeve.of, sleeve.rows.len()), (1, 6, 4));
        b.player.toggle();
        run(&mut b, 2.0);
        assert_ne!(b.picture().unwrap(), built_in, "its own cover");
        let prints = b.printed;
        b.picture();
        assert_eq!(b.printed, prints, "printed once, not every frame");

        // turn it over: the wheel moves along the list, and a click plays what it points at
        b.click(SPINE, &mut io);
        run(&mut b, 2.0);
        assert_eq!(b.regions().0.iter().filter(|r| r.0 >= TRACK).count(), 4);
        for _ in 0..10 {
            b.wheel(108.0);
        }
        assert_eq!((b.player.volume, b.player.row_name(0, b.scroll).as_str()), (6, "3"), "the list moved, not the volume, and stops at the end");
        run(&mut b, 0.1);
        assert_eq!(b.hint(TRACK + 3).as_deref(), Some("play 6"));
        b.click(TRACK + 3, &mut io);
        assert!(b.player.on && b.player.number().as_deref() == Some("6 / 6") && !b.show_back);
        let _ = std::fs::remove_dir_all(&d);
    }
}
