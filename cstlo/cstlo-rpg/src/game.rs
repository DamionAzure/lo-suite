//! The game proper: walking the field, talking, shopping, resting, and handing over to battles.

use crate::art::*;
use crate::battle::*;
use crate::data::*;
use crate::draw;
use crate::map::*;
use crate::ui::*;
use crate::{TILE, VIEW_H, VIEW_W};
use cstlo::render::Framebuffer;

/// One frame of player input. `dx`/`dy` are held directions; the rest are presses this frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct Input {
    pub dx: i32,
    pub dy: i32,
    pub up: bool,
    pub down: bool,
    pub left: bool,
    pub right: bool,
    pub ok: bool,
    pub cancel: bool,
    pub menu: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scene {
    Field,
    Dialog,
    Shop,
    Menu,
    Intro,
    Battle,
    Results,
    GameOver,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NpcId {
    Elder,
    Clerk,
    Guard,
    Sailor,
    Child,
    Weaver,
}

#[derive(Clone, Copy, Debug)]
pub struct Npc {
    pub id: NpcId,
    pub map: MapId,
    pub x: i32,
    pub y: i32,
    pub look: Look,
    pub face: Face,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    BuyPass,
    Rest,
    FaceTheWyrm,
}

#[derive(Clone, Debug)]
pub struct Dialog {
    pub speaker: &'static str,
    pub pages: Vec<String>,
    pub i: usize,
    pub t: f32,
    pub choice: Option<(Choice, bool)>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Flags {
    pub elder: bool,
    pub pass: bool,
    pub boss_dead: bool,
    pub declined: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuPage {
    Main(usize),
    Items(usize),
    Target(Item, usize),
    Status(usize),
}

pub const PASS_PRICE: u32 = 50;
pub const INN_PRICE: u32 = 30;
const SPEED: f32 = 64.0;

pub struct Game {
    pub party: Party,
    pub map: Map,
    pub scene: Scene,
    pub px: f32,
    pub py: f32,
    pub face: Face,
    walk: f32,
    moving: bool,
    pub npcs: Vec<Npc>,
    pub flags: Flags,
    pub dialog: Option<Dialog>,
    pub shop_cur: usize,
    pub shop_msg: String,
    pub menu: MenuPage,
    pub menu_msg: String,
    pub battle: Option<Battle>,
    pub intro_t: f32,
    pending: (Vec<Foe>, bool),
    pub results: Vec<String>,
    pub res_i: usize,
    end_t: f32,
    pub t: f32,
    rng: Rng,
    enc_left: f32,
    /// 0 clear .. 1 black; `fade_to` is where we go when it is black.
    pub fade: f32,
    fade_dir: f32,
    fade_to: Option<(MapId, (i32, i32))>,
    pub battles_won: u32,
    /// Set when the Tidewyrm is beaten: the demo's ending has been shown.
    pub finished: bool,
}

fn npcs() -> Vec<Npc> {
    let n = |id, map, x, y, look, face| Npc { id, map, x, y, look, face };
    vec![
        n(NpcId::Elder, MapId::Town, 21, 11, Look { skin: Rgb3(236, 196, 166), hair: Rgb3(236, 236, 240), cloth: Rgb3(120, 70, 120), accent: Rgb3(226, 190, 92), hat: Hat::Cap }, Face::Down),
        n(NpcId::Clerk, MapId::Town, 19, 17, Look { skin: Rgb3(230, 188, 150), hair: Rgb3(70, 50, 40), cloth: Rgb3(190, 60, 60), accent: Rgb3(250, 230, 190), hat: Hat::Cap }, Face::Down),
        n(NpcId::Guard, MapId::Town, 17, 27, Look { skin: Rgb3(226, 184, 150), hair: Rgb3(60, 50, 50), cloth: Rgb3(80, 100, 150), accent: Rgb3(220, 220, 230), hat: Hat::Helm }, Face::Right),
        n(NpcId::Sailor, MapId::Town, 33, 13, Look { skin: Rgb3(210, 160, 120), hair: Rgb3(40, 40, 50), cloth: Rgb3(240, 240, 240), accent: Rgb3(60, 80, 160), hat: Hat::Cap }, Face::Left),
        n(NpcId::Child, MapId::Town, 24, 22, Look { skin: Rgb3(244, 210, 180), hair: Rgb3(150, 90, 50), cloth: Rgb3(230, 190, 70), accent: Rgb3(220, 80, 80), hat: Hat::None }, Face::Down),
        n(NpcId::Weaver, MapId::Town, 9, 16, Look { skin: Rgb3(236, 200, 170), hair: Rgb3(150, 80, 60), cloth: Rgb3(150, 110, 160), accent: Rgb3(240, 200, 120), hat: Hat::Hood }, Face::Right),
    ]
}

#[allow(non_snake_case)]
fn Rgb3(r: u8, g: u8, b: u8) -> cstlo::color::Rgb {
    cstlo::color::Rgb(r, g, b)
}

fn dialog(speaker: &'static str, pages: &[&str]) -> Dialog {
    Dialog { speaker, pages: pages.iter().map(|s| s.to_string()).collect(), i: 0, t: 0.0, choice: None }
}

impl Game {
    pub fn new() -> Game {
        let mut g = Game {
            party: Party::new(),
            map: Map::get(MapId::Town),
            scene: Scene::Dialog,
            px: 19.0 * 16.0 + 8.0,
            py: 24.0 * 16.0 + 14.0,
            face: Face::Up,
            walk: 0.0,
            moving: false,
            npcs: npcs(),
            flags: Flags::default(),
            dialog: None,
            shop_cur: 0,
            shop_msg: String::new(),
            menu: MenuPage::Main(0),
            menu_msg: String::new(),
            battle: None,
            intro_t: 0.0,
            pending: (vec![], false),
            results: vec![],
            res_i: 0,
            end_t: 0.0,
            t: 0.0,
            rng: Rng(0x5eed_1234_abcd_0001),
            enc_left: 300.0,
            fade: 0.0,
            fade_dir: 0.0,
            fade_to: None,
            battles_won: 0,
            finished: false,
        };
        g.dialog = Some(dialog(
            "",
            &[
                "Lantern Quay. The lamps along the harbour are lit one by one at dusk, and tonight the sea is quiet.",
                "Something is wrong, though. Fishing boats have not come home for three days.\nSpeak with Elder Marrow by the great hall.",
            ],
        ));
        g
    }

    pub fn tile(&self) -> (i32, i32) {
        ((self.px / TILE as f32).floor() as i32, ((self.py - 2.0) / TILE as f32).floor() as i32)
    }

    pub fn teleport(&mut self, id: MapId, at: (i32, i32)) {
        self.map = Map::get(id);
        self.px = at.0 as f32 * 16.0 + 8.0;
        self.py = at.1 as f32 * 16.0 + 14.0;
        self.enc_left = 260.0 + self.rng.f() * 200.0;
        self.flags.declined = false;
    }

    fn npc_at(&self, x: i32, y: i32) -> Option<Npc> {
        self.npcs.iter().copied().find(|n| n.map == self.map.id && n.x == x && n.y == y)
    }

    fn free(&self, x: f32, y: f32) -> bool {
        let (x0, x1) = (((x - 5.0) / 16.0).floor() as i32, ((x + 4.99) / 16.0).floor() as i32);
        let (y0, y1) = (((y - 5.0) / 16.0).floor() as i32, ((y - 0.01) / 16.0).floor() as i32);
        for ty in y0..=y1 {
            for tx in x0..=x1 {
                if self.map.blocked(tx, ty) || self.npc_at(tx, ty).is_some() {
                    return false;
                }
            }
        }
        true
    }

    pub fn step(&mut self, dt: f32, inp: &Input) {
        self.t += dt;
        // screen fades
        if self.fade_dir != 0.0 {
            self.fade = (self.fade + self.fade_dir * dt * 4.0).clamp(0.0, 1.0);
            if self.fade_dir > 0.0 && self.fade >= 1.0 {
                if let Some((m, at)) = self.fade_to.take() {
                    self.teleport(m, at);
                }
                self.fade_dir = -1.0;
            } else if self.fade_dir < 0.0 && self.fade <= 0.0 {
                self.fade_dir = 0.0;
            }
        }
        if self.fade_dir > 0.0 {
            return;
        }
        match self.scene {
            Scene::Field => self.field_step(dt, inp),
            Scene::Dialog => self.dialog_step(dt, inp),
            Scene::Shop => self.shop_step(inp),
            Scene::Menu => self.menu_step(inp),
            Scene::Intro => {
                self.intro_t += dt;
                if self.intro_t >= 0.9 {
                    let (foes, boss) = self.pending.clone();
                    self.battle = Some(Battle::new(&self.party, &foes, boss, self.rng.next()));
                    self.scene = Scene::Battle;
                    self.end_t = 0.0;
                }
            }
            Scene::Battle => self.battle_step(dt, inp),
            Scene::Results => {
                if inp.ok {
                    self.res_i += 1;
                    if self.res_i >= self.results.len() {
                        self.after_results();
                    }
                }
            }
            Scene::GameOver => {
                if inp.ok {
                    self.party.rest();
                    self.party.gil /= 2;
                    self.battle = None;
                    self.scene = Scene::Dialog;
                    self.fade_to = Some((MapId::Town, (32, 10)));
                    self.fade_dir = 1.0;
                    self.dialog = Some(dialog("", &["You wake in a bed at the Lantern Inn. Someone has kindly paid for your rest, and borrowed half your gil for it."]));
                }
            }
        }
    }

    fn field_step(&mut self, dt: f32, inp: &Input) {
        if inp.menu {
            self.scene = Scene::Menu;
            self.menu = MenuPage::Main(0);
            self.menu_msg.clear();
            return;
        }
        let (mut dx, mut dy) = (inp.dx.signum() as f32, inp.dy.signum() as f32);
        self.moving = dx != 0.0 || dy != 0.0;
        if self.moving {
            if dx != 0.0 && dy != 0.0 {
                dx *= 0.7071;
                dy *= 0.7071;
            }
            self.face = if dy.abs() >= dx.abs() && dy != 0.0 {
                if dy < 0.0 { Face::Up } else { Face::Down }
            } else if dx < 0.0 {
                Face::Left
            } else {
                Face::Right
            };
            let (ox, oy) = (self.px, self.py);
            let nx = self.px + dx * SPEED * dt;
            if self.free(nx, self.py) {
                self.px = nx;
            }
            let ny = self.py + dy * SPEED * dt;
            if self.free(self.px, ny) {
                self.py = ny;
            }
            let moved = ((self.px - ox).powi(2) + (self.py - oy).powi(2)).sqrt();
            self.walk += moved * 0.35;
            if moved < 0.001 {
                self.moving = false;
            }
            // wild monsters on the grass
            let (tx, ty) = self.tile();
            if self.map.wild && self.map.ground_at(tx, ty) == Ground::Grass && !(self.flags.boss_dead && ty > 38) {
                self.enc_left -= moved;
                if self.enc_left <= 0.0 && ty > 3 && ty < 40 {
                    self.encounter(ty);
                    return;
                }
            }
        }
        if !self.moving {
            self.walk = 0.0;
        }
        let (tx, ty) = self.tile();
        if let Some(e) = self.map.exit_at(tx, ty) {
            if self.map.id == MapId::Town && !(self.flags.pass && self.flags.elder) {
                self.py -= 22.0;
                self.dialog = Some(if !self.flags.elder {
                    dialog("Gate Guard", &["Halt. The road is closed by order of the Elder. Go and see her first."])
                } else {
                    dialog("Gate Guard", &["The Elder says you may go, but the road needs a pass. Get one at the ticket booth in the square, fifty gil."])
                });
                self.scene = Scene::Dialog;
                return;
            }
            self.fade_to = Some((e.to, e.at));
            self.fade_dir = 1.0;
            return;
        }
        // the cove
        if self.map.id == MapId::Road && !self.flags.boss_dead {
            if ty < 36 {
                self.flags.declined = false;
            }
            if ty >= 40 && !self.flags.declined {
                let mut d = dialog("", &["The water at the end of the cove is perfectly still. Then it rises.\n\nFace the Tidewyrm now? (Rest at the inn first if you are hurt.)"]);
                d.choice = Some((Choice::FaceTheWyrm, true));
                self.dialog = Some(d);
                self.scene = Scene::Dialog;
                return;
            }
        }
        if inp.ok {
            self.interact();
        }
    }

    fn interact(&mut self) {
        let (fx, fy) = match self.face {
            Face::Up => (0, -1),
            Face::Down => (0, 1),
            Face::Left => (-1, 0),
            Face::Right => (1, 0),
        };
        let ft = (((self.px + fx as f32 * 11.0) / 16.0).floor() as i32, ((self.py - 4.0 + fy as f32 * 11.0) / 16.0).floor() as i32);
        if let Some(n) = self.npc_at(ft.0, ft.1) {
            self.talk(n);
            return;
        }
        if let Some(d) = self.map.door_at(ft.0, ft.1) {
            match d.kind {
                DoorKind::Shop => {
                    self.scene = Scene::Shop;
                    self.shop_cur = 0;
                    self.shop_msg = "Welcome! Everything for the road.".into();
                }
                DoorKind::Inn => {
                    let mut dlg = dialog("Innkeeper", &[&format!("A bed for the night is {INN_PRICE} gil, and you will wake fully restored. Rest?")]);
                    dlg.choice = Some((Choice::Rest, true));
                    self.dialog = Some(dlg);
                    self.scene = Scene::Dialog;
                }
                DoorKind::Locked => {
                    self.dialog = Some(dialog("", &["Locked. Nobody answers."]));
                    self.scene = Scene::Dialog;
                }
            }
        }
    }

    fn talk(&mut self, n: Npc) {
        let f = self.flags;
        let d = match n.id {
            NpcId::Elder if f.boss_dead => dialog("Elder Marrow", &["The boats are home. The whole quay is singing your names.", "Thank you. Truly. This is only the first chapter of Lantern Quay's story, but you have written a fine opening."]),
            NpcId::Elder if f.elder => dialog("Elder Marrow", &["The Tidewyrm sleeps in the cove at the end of the Harbour Road. Monsters crowd the grass between here and there.", "Buy a pass at the ticket booth, stock up at the shop, and rest at the inn. Go with the light."]),
            NpcId::Elder => {
                self.flags.elder = true;
                dialog("Elder Marrow", &[
                    "Travellers! The sea gods must have sent you. Three days ago something dark coiled itself into the cove, and the boats have not returned.",
                    "Follow the Harbour Road to the cove and drive the Tidewyrm out. The road is closed, but the gate guard will let you through with a pass.",
                    "Get the pass at the ticket booth in the square. And take care on the grass: wild things have been wandering up from the marsh.",
                ])
            }
            NpcId::Clerk if f.pass => dialog("Ticket Clerk", &["Your Harbour Road pass is stamped and good. Mind the wisps, they hate the cold."]),
            NpcId::Clerk => {
                let mut d = dialog("Ticket Clerk", &[&format!("A Harbour Road pass, fifty gil, stamped by the Elder's own seal. Shall I write you one? ({} gil)", self.party.gil)]);
                d.choice = Some((Choice::BuyPass, true));
                d
            }
            NpcId::Guard => dialog("Gate Guard", &[if f.pass && f.elder { "Pass in order. Through you go." } else { "No pass, no road." }]),
            NpcId::Sailor => dialog("Sailor", &["Bog slimes melt under lightning. Rock crabs too. Odo's Bolt is something else once he learns it.", "Fire is no use against wisps, though. Frost, that is what they fear."]),
            NpcId::Child => dialog("Child", &["I saw the water go dark! It looked at me. I am not scared. Much."]),
            NpcId::Weaver => dialog("Weaver", &["These sails will catch the first wind that blows when the boats come home. I am sure of it."]),
        };
        self.dialog = Some(d);
        self.scene = Scene::Dialog;
    }

    fn encounter(&mut self, ty: i32) {
        let n = 1 + self.rng.below(if ty > 20 { 3 } else { 2 }) + (ty > 28) as usize;
        let mut pool = vec![Foe::DockRat, Foe::BogSlime];
        if ty > 9 {
            pool.push(Foe::Wisp);
        }
        if ty > 18 {
            pool.push(Foe::Crab);
        }
        let foes: Vec<Foe> = (0..n.min(4)).map(|_| pool[self.rng.below(pool.len())]).collect();
        self.start_battle(foes, false);
    }

    pub fn start_battle(&mut self, foes: Vec<Foe>, boss: bool) {
        self.pending = (foes, boss);
        self.scene = Scene::Intro;
        self.intro_t = 0.0;
        self.enc_left = 240.0 + self.rng.f() * 240.0;
    }

    fn dialog_step(&mut self, dt: f32, inp: &Input) {
        let Some(mut d) = self.dialog.take() else {
            self.scene = Scene::Field;
            return;
        };
        d.t += dt;
        let full = d.pages[d.i].chars().count();
        let shown = (d.t * 48.0) as usize;
        let last = d.i + 1 >= d.pages.len();
        let done = shown >= full;
        if d.choice.is_some() && last && done && (inp.up || inp.down || inp.left || inp.right) {
            let c = d.choice.as_mut().unwrap();
            c.1 = !c.1;
        }
        if inp.ok {
            if !done {
                d.t = 1000.0;
            } else if !last {
                d.i += 1;
                d.t = 0.0;
            } else if let Some((c, yes)) = d.choice {
                self.scene = Scene::Field;
                if yes {
                    self.choose(c);
                } else if c == Choice::FaceTheWyrm {
                    self.flags.declined = true;
                    self.py -= 24.0;
                }
                return;
            } else {
                self.scene = Scene::Field;
                return;
            }
        } else if inp.cancel && done && last && d.choice.is_some() {
            let c = d.choice.unwrap().0;
            self.scene = Scene::Field;
            if c == Choice::FaceTheWyrm {
                self.flags.declined = true;
                self.py -= 24.0;
            }
            return;
        }
        self.dialog = Some(d);
    }

    fn choose(&mut self, c: Choice) {
        match c {
            Choice::BuyPass => {
                if self.party.gil >= PASS_PRICE {
                    self.party.gil -= PASS_PRICE;
                    self.flags.pass = true;
                    self.say("Ticket Clerk", "Stamped and sealed! The gate guard will wave you through. Good luck out there.");
                } else {
                    self.say("Ticket Clerk", "Ah, you are short. Come back with fifty gil. Monsters on the road drop a little now and then.");
                }
            }
            Choice::Rest => {
                if self.party.gil >= INN_PRICE {
                    self.party.gil -= INN_PRICE;
                    self.party.rest();
                    self.say("Innkeeper", "Sleep well... Good morning! You are fully rested.");
                } else {
                    self.say("Innkeeper", "A bed is thirty gil. Come back when you can pay.");
                }
            }
            Choice::FaceTheWyrm => self.start_battle(vec![Foe::Tidewyrm], true),
        }
    }

    fn say(&mut self, who: &'static str, s: &str) {
        self.dialog = Some(dialog(who, &[s]));
        self.scene = Scene::Dialog;
    }

    fn shop_step(&mut self, inp: &Input) {
        let n = Item::ALL.len() + 1;
        if inp.down || inp.right {
            self.shop_cur = (self.shop_cur + 1) % n;
        }
        if inp.up || inp.left {
            self.shop_cur = (self.shop_cur + n - 1) % n;
        }
        if inp.cancel {
            self.scene = Scene::Field;
        } else if inp.ok {
            if self.shop_cur == n - 1 {
                self.scene = Scene::Field;
                return;
            }
            let it = Item::ALL[self.shop_cur];
            if self.party.count(it) >= 9 {
                self.shop_msg = "You cannot carry more than nine.".into();
            } else if self.party.gil >= it.price() {
                self.party.gil -= it.price();
                self.party.inv[it.index()] += 1;
                self.shop_msg = format!("One {}, thank you!", it.name());
            } else {
                self.shop_msg = "You cannot afford that.".into();
            }
        }
    }

    fn menu_step(&mut self, inp: &Input) {
        let step = |c: usize, n: usize| -> usize {
            let mut c = c.min(n.saturating_sub(1));
            if n > 0 {
                if inp.down || inp.right {
                    c = (c + 1) % n;
                }
                if inp.up || inp.left {
                    c = (c + n - 1) % n;
                }
            }
            c
        };
        if inp.menu {
            self.scene = Scene::Field;
            return;
        }
        match self.menu.clone() {
            MenuPage::Main(c) => {
                let c = step(c, 3);
                self.menu = MenuPage::Main(c);
                if inp.cancel {
                    self.scene = Scene::Field;
                } else if inp.ok {
                    self.menu = match c {
                        0 => MenuPage::Items(0),
                        1 => MenuPage::Status(0),
                        _ => {
                            self.scene = Scene::Field;
                            MenuPage::Main(0)
                        }
                    };
                }
            }
            MenuPage::Items(c) => {
                let c = step(c, Item::ALL.len());
                self.menu = MenuPage::Items(c);
                if inp.cancel {
                    self.menu = MenuPage::Main(0);
                } else if inp.ok {
                    let it = Item::ALL[c];
                    if self.party.count(it) > 0 {
                        self.menu = MenuPage::Target(it, 0);
                    } else {
                        self.menu_msg = format!("No {} left.", it.name());
                    }
                }
            }
            MenuPage::Target(it, c) => {
                let c = step(c, self.party.heroes.len());
                self.menu = MenuPage::Target(it, c);
                if inp.cancel {
                    self.menu = MenuPage::Items(it.index());
                } else if inp.ok {
                    let h = &mut self.party.heroes[c];
                    let (hp_full, mp_full) = (h.hp >= h.max_hp(), h.mp >= h.max_mp());
                    let useless = match it {
                        Item::Potion | Item::Tonic => hp_full,
                        Item::Ether => mp_full,
                    };
                    if useless || h.hp <= 0 {
                        self.menu_msg = "It would have no effect.".into();
                    } else {
                        match it {
                            Item::Potion => h.hp = (h.hp + 60).min(h.max_hp()),
                            Item::Tonic => h.hp = h.max_hp(),
                            Item::Ether => h.mp = (h.mp + 20).min(h.max_mp()),
                        }
                        self.party.inv[it.index()] -= 1;
                        self.menu_msg = format!("Used a {}.", it.name());
                    }
                }
            }
            MenuPage::Status(c) => {
                let c = step(c, self.party.heroes.len());
                self.menu = MenuPage::Status(c);
                if inp.cancel || inp.ok {
                    self.menu = MenuPage::Main(1);
                }
            }
        }
    }

    fn battle_step(&mut self, dt: f32, inp: &Input) {
        let Some(mut b) = self.battle.take() else {
            self.scene = Scene::Field;
            return;
        };
        b.step(dt, inp, &mut self.party);
        if let Some(o) = b.outcome.clone() {
            self.end_t += dt;
            if self.end_t >= 0.8 && inp.ok {
                match o {
                    Outcome::Victory { exp, gil } => {
                        self.battles_won += 1;
                        self.party.gil += gil;
                        let mut lines = vec![format!("Victory!  Gained {exp} EXP and {gil} gil.")];
                        let mut level_lines = vec![];
                        for h in &mut self.party.heroes {
                            if h.hp <= 0 {
                                h.hp = 1;
                            }
                            level_lines.extend(h.gain(exp));
                        }
                        for chunk in level_lines.chunks(3) {
                            lines.push(chunk.join("\n"));
                        }
                        self.results = lines;
                        self.res_i = 0;
                        self.scene = Scene::Results;
                        if b.boss {
                            self.flags.boss_dead = true;
                        }
                    }
                    Outcome::Defeat => self.scene = Scene::GameOver,
                    Outcome::Fled => {
                        for h in &mut self.party.heroes {
                            h.hp = h.hp.max(1);
                        }
                        self.scene = Scene::Field;
                        self.py -= 8.0;
                    }
                }
                self.battle = Some(b);
                return;
            }
        }
        self.battle = Some(b);
    }

    fn after_results(&mut self) {
        self.battle = None;
        self.scene = Scene::Field;
        if self.flags.boss_dead && !self.finished {
            self.finished = true;
            self.scene = Scene::Dialog;
            self.dialog = Some(dialog("", &[
                "The Tidewyrm slides back beneath the waves, and the cove falls quiet. Out on the water, one by one, the lost lanterns of the fishing fleet flicker on.",
                "LANTERN QUAY - demo complete. Thank you for playing!\n\nWalk back to town and speak with Elder Marrow, or keep exploring the road.",
            ]));
        }
    }

    // ---- drawing -----------------------------------------------------------------------------

    fn camera(&self) -> (i32, i32) {
        let (mw, mh) = (self.map.w * TILE, self.map.h * TILE);
        let cx = (self.px - VIEW_W as f32 / 2.0).round() as i32;
        let cy = (self.py - 8.0 - VIEW_H as f32 / 2.0).round() as i32;
        (cx.clamp(0, (mw - VIEW_W as i32).max(0)), cy.clamp(0, (mh - VIEW_H as i32).max(0)))
    }

    pub fn render(&self, fb: &mut Framebuffer) {
        if fb.width() != VIEW_W || fb.height() != VIEW_H {
            fb.resize(VIEW_W, VIEW_H);
        }
        if let (Scene::Battle | Scene::Results | Scene::GameOver, Some(b)) = (self.scene, &self.battle) {
            draw::battle(fb, b, &self.party, self.t);
            return;
        }
        self.render_field(fb);
        if self.scene == Scene::Intro {
            // the screen closes in around the party in a spiral of blocks
            let k = (self.intro_t / 0.9).clamp(0.0, 1.0);
            for by in 0..(VIEW_H / 16) {
                for bx in 0..(VIEW_W / 16) {
                    let d = (((bx as f32 - 15.0).powi(2) + (by as f32 - 8.5).powi(2)).sqrt() / 18.0).min(1.0);
                    let swirl = crate::paint::hash(bx as i32, by as i32, 3) * 0.3;
                    if k * 1.35 > d * 0.8 + swirl * 0.5 {
                        crate::paint::rect(fb, bx as i32 * 16, by as i32 * 16, 16, 16, cstlo::color::Rgb(8, 8, 24));
                    }
                }
            }
        }
        if self.fade > 0.0 {
            let f = 1.0 - self.fade;
            for p in fb.pixels_mut() {
                *p = p.scale(f);
            }
        }
    }

    fn render_field(&self, fb: &mut Framebuffer) {
        let cam = self.camera();
        let mut ents: Vec<draw::Ent> = self
            .npcs
            .iter()
            .filter(|n| n.map == self.map.id)
            .map(|n| draw::Ent { x: n.x as f32 * 16.0 + 8.0, y: n.y as f32 * 16.0 + 14.0, look: n.look, face: n.face, pose: Pose::default() })
            .collect();
        ents.push(draw::Ent { x: self.px, y: self.py, look: KESS, face: self.face, pose: Pose { walk: if self.moving { self.walk } else { 0.0 }, ..Default::default() } });
        // the other two follow in a line, a short way behind
        let mut extra: Vec<(f32, Box<dyn Fn(&mut Framebuffer, i32, i32)>)> = vec![];
        if self.map.id == MapId::Road && !self.flags.boss_dead {
            let t = self.t;
            // ripples and two glowing eyes at the end of the cove
            extra.push((
                44.0 * 16.0,
                Box::new(move |fb, cx, cy| {
                    let (x, y) = (17.5 * 16.0 - cx as f32, 44.2 * 16.0 - cy as f32);
                    for k in 0..3 {
                        let ph = (t * 0.5 + k as f32 / 3.0).fract();
                        crate::paint::ellipse(fb, x, y, 10.0 + ph * 40.0, 3.0 + ph * 10.0, cstlo::color::Rgb(230, 245, 255), 0.4 * (1.0 - ph));
                    }
                    let blink = if (t * 0.7).fract() > 0.93 { 0.0 } else { 1.0 };
                    if blink > 0.0 {
                        crate::paint::disc(fb, x - 9.0, y - 3.0, 2.5, cstlo::color::Rgb(255, 230, 90));
                        crate::paint::disc(fb, x + 9.0, y - 3.0, 2.5, cstlo::color::Rgb(255, 230, 90));
                    }
                }),
            ));
        }
        draw::field(fb, &self.map, cam, self.t, &ents, &extra);
    }

    // ---- UI ----------------------------------------------------------------------------------

    pub fn ui(&self) -> Vec<UiItem> {
        let mut v = vec![];
        let w = VIEW_W as f32;
        match self.scene {
            Scene::Field => {
                if self.map.id == MapId::Town || self.map.id == MapId::Road {
                    // area name, fading out after arrival
                    let a = ((3.0 - self.t % 1000.0).clamp(0.0, 1.0)).min(1.0);
                    let _ = a;
                }
                let name = self.map.name;
                v.push(UiItem::Window { x: 6.0, y: 6.0, w: 12.0 + name.len() as f32 * 6.8, h: 20.0 });
                text(&mut v, 12.0, 9.0, name, 12.0, WHITE);
                v.push(UiItem::Window { x: w - 82.0, y: 6.0, w: 76.0, h: 20.0 });
                text(&mut v, w - 76.0, 9.0, format!("{} gil", self.party.gil), 12.0, GOLD);
            }
            Scene::Dialog => {
                if let Some(d) = &self.dialog {
                    let shown = (d.t * 48.0) as usize;
                    let page: String = d.pages[d.i].chars().take(shown).collect();
                    v.push(UiItem::Window { x: 20.0, y: 190.0, w: w - 40.0, h: 74.0 });
                    if !d.speaker.is_empty() {
                        v.push(UiItem::Window { x: 30.0, y: 174.0, w: 14.0 + d.speaker.len() as f32 * 7.0, h: 22.0 });
                        text(&mut v, 37.0, 177.0, d.speaker, 12.0, GOLD);
                    }
                    for (i, l) in wrap(&page, 56).iter().take(5).enumerate() {
                        text(&mut v, 34.0, 200.0 + i as f32 * 14.0, l.clone(), 12.0, WHITE);
                    }
                    let full = d.pages[d.i].chars().count();
                    if shown >= full {
                        if let Some((c, yes)) = d.choice {
                            if d.i + 1 >= d.pages.len() {
                                let _ = c;
                                v.push(UiItem::Window { x: w - 120.0, y: 130.0, w: 90.0, h: 50.0 });
                                text(&mut v, w - 92.0, 136.0, "Yes", 12.0, WHITE);
                                text(&mut v, w - 92.0, 154.0, "No", 12.0, WHITE);
                                v.push(UiItem::Cursor { x: w - 110.0, y: if yes { 136.0 } else { 154.0 } });
                            }
                        } else if d.i + 1 < d.pages.len() || true {
                            text(&mut v, w - 40.0, 250.0, "v", 10.0, GREY);
                        }
                    }
                }
            }
            Scene::Shop => {
                v.push(UiItem::Window { x: 90.0, y: 30.0, w: 300.0, h: 170.0 });
                text(&mut v, 104.0, 38.0, "ITEM SHOP", 12.0, GOLD);
                text(&mut v, 320.0, 38.0, format!("{} gil", self.party.gil), 12.0, GOLD);
                for (i, it) in Item::ALL.iter().enumerate() {
                    let y = 62.0 + i as f32 * 18.0;
                    text(&mut v, 124.0, y, it.name(), 12.0, WHITE);
                    text(&mut v, 224.0, y, format!("{:>4} gil", it.price()), 12.0, GOLD);
                    text(&mut v, 320.0, y, format!("have {}", self.party.count(*it)), 12.0, GREY);
                }
                text(&mut v, 124.0, 62.0 + 3.0 * 18.0, "Leave", 12.0, WHITE);
                v.push(UiItem::Cursor { x: 104.0, y: 62.0 + self.shop_cur as f32 * 18.0 });
                if self.shop_cur < Item::ALL.len() {
                    text(&mut v, 104.0, 150.0, Item::ALL[self.shop_cur].info(), 11.0, BLUE);
                }
                text(&mut v, 104.0, 172.0, self.shop_msg.clone(), 11.0, GREEN);
            }
            Scene::Menu => self.menu_ui(&mut v),
            Scene::Intro => {}
            Scene::Battle => {
                if let Some(b) = &self.battle {
                    self.battle_ui(&mut v, b);
                }
            }
            Scene::Results => {
                if self.battle.is_some() {
                    v.push(UiItem::Window { x: 70.0, y: 60.0, w: 340.0, h: 110.0 });
                    for (i, l) in wrap(&self.results[self.res_i.min(self.results.len() - 1)], 44).iter().enumerate() {
                        text(&mut v, 86.0, 74.0 + i as f32 * 16.0, l.clone(), 12.0, if i == 0 && self.res_i == 0 { GOLD } else { WHITE });
                    }
                }
            }
            Scene::GameOver => {
                v.push(UiItem::Fade(0.55));
                v.push(UiItem::Window { x: 110.0, y: 100.0, w: 260.0, h: 60.0 });
                text(&mut v, 132.0, 112.0, "The party has fallen...", 12.0, RED);
                text(&mut v, 132.0, 132.0, "Press OK to wake at the inn.", 11.0, GREY);
            }
        }
        if self.fade > 0.0 {
            v.push(UiItem::Fade(self.fade));
        }
        v
    }

    fn menu_ui(&self, v: &mut Vec<UiItem>) {
        v.push(UiItem::Window { x: 10.0, y: 10.0, w: 130.0, h: 80.0 });
        for (i, s) in ["Items", "Status", "Close"].iter().enumerate() {
            text(v, 36.0, 20.0 + i as f32 * 20.0, *s, 12.0, WHITE);
        }
        if let MenuPage::Main(c) = self.menu {
            v.push(UiItem::Cursor { x: 18.0, y: 20.0 + c as f32 * 20.0 });
        }
        v.push(UiItem::Window { x: 10.0, y: 96.0, w: 130.0, h: 30.0 });
        text(v, 20.0, 104.0, format!("{} gil", self.party.gil), 12.0, GOLD);
        // party panel
        v.push(UiItem::Window { x: 150.0, y: 10.0, w: 320.0, h: 252.0 });
        for (i, h) in self.party.heroes.iter().enumerate() {
            let y = 22.0 + i as f32 * 62.0;
            text(v, 166.0, y, format!("{}  ({})", h.d().name, h.d().title), 12.0, WHITE);
            text(v, 380.0, y, format!("Lv {}", h.level), 12.0, GOLD);
            text(v, 166.0, y + 18.0, format!("HP {:>3}/{:<3}", h.hp, h.max_hp()), 11.0, GREEN);
            v.push(UiItem::Bar { x: 258.0, y: y + 21.0, w: 190.0, h: 6.0, frac: h.hp as f32 / h.max_hp() as f32, col: [0.4, 0.9, 0.5, 1.0] });
            text(v, 166.0, y + 32.0, format!("MP {:>3}/{:<3}", h.mp, h.max_mp()), 11.0, BLUE);
            v.push(UiItem::Bar { x: 258.0, y: y + 35.0, w: 190.0, h: 6.0, frac: h.mp as f32 / h.max_mp().max(1) as f32, col: [0.4, 0.6, 1.0, 1.0] });
            text(v, 166.0, y + 46.0, format!("EXP {} / {}", h.exp, exp_for(h.level)), 10.0, GREY);
        }
        match &self.menu {
            MenuPage::Items(c) | MenuPage::Target(_, c) if matches!(self.menu, MenuPage::Items(_)) => {
                v.push(UiItem::Window { x: 10.0, y: 134.0, w: 130.0, h: 90.0 });
                for (i, it) in Item::ALL.iter().enumerate() {
                    text(v, 36.0, 142.0 + i as f32 * 20.0, format!("{} x{}", it.name(), self.party.count(*it)), 11.0, if self.party.count(*it) > 0 { WHITE } else { GREY });
                }
                v.push(UiItem::Cursor { x: 18.0, y: 142.0 + *c as f32 * 20.0 });
                text(v, 14.0, 206.0, Item::ALL[*c].info(), 9.0, BLUE);
            }
            MenuPage::Target(it, c) => {
                text(v, 14.0, 140.0, format!("Use {} on...", it.name()), 11.0, WHITE);
                v.push(UiItem::Cursor { x: 152.0, y: 22.0 + *c as f32 * 62.0 });
            }
            MenuPage::Status(c) => {
                v.push(UiItem::Cursor { x: 152.0, y: 22.0 + *c as f32 * 62.0 });
                let h = &self.party.heroes[*c];
                v.push(UiItem::Window { x: 10.0, y: 134.0, w: 130.0, h: 118.0 });
                for (i, (k, val)) in [("Attack", h.atk()), ("Magic", h.mag()), ("Defence", h.defence()), ("Speed", h.spd())].iter().enumerate() {
                    text(v, 18.0, 142.0 + i as f32 * 16.0, format!("{k:<8}{val:>3}"), 11.0, WHITE);
                }
                let sp: Vec<&str> = h.spells().iter().map(|s| s.name()).collect();
                text(v, 18.0, 210.0, format!("Skill: {}", h.d().skill), 10.0, GOLD);
                text(v, 18.0, 224.0, if sp.is_empty() { "No spells yet".to_string() } else { sp.join(" ") }, 10.0, BLUE);
            }
            _ => {}
        }
        if !self.menu_msg.is_empty() {
            text(v, 160.0, 250.0, self.menu_msg.clone(), 10.0, GREEN);
        }
    }

    fn battle_ui(&self, v: &mut Vec<UiItem>, b: &Battle) {
        let w = VIEW_W as f32;
        // party panel (right) and monster list (left)
        v.push(UiItem::Window { x: 4.0, y: 202.0, w: 140.0, h: 66.0 });
        v.push(UiItem::Window { x: 150.0, y: 202.0, w: w - 154.0, h: 66.0 });
        for (i, f) in b.foes.iter().enumerate() {
            let col = if f.alive() { WHITE } else { GREY };
            text(v, 14.0, 208.0 + i as f32 * 14.0, f.name, 11.0, col);
        }
        for (i, h) in b.heroes.iter().enumerate() {
            let y = 208.0 + i as f32 * 20.0;
            let active = matches!(b.menu, Menu::Command { actor, .. } | Menu::Magic { actor, .. } | Menu::Items { actor, .. } | Menu::Target { actor, .. } if actor == i);
            let col = if !h.alive() { RED } else if active { GOLD } else { WHITE };
            text(v, 162.0, y, h.name, 12.0, col);
            let lowhp = h.hp * 4 < h.max_hp;
            text(v, 218.0, y, format!("{:>3}/{:<3}", h.hp, h.max_hp), 11.0, if lowhp { RED } else { WHITE });
            text(v, 282.0, y, format!("MP {:>2}", h.mp), 11.0, BLUE);
            v.push(UiItem::Bar { x: 334.0, y: y + 3.0, w: 118.0, h: 7.0, frac: if h.alive() { h.atb } else { 0.0 }, col: if h.atb >= 1.0 { [1.0, 0.9, 0.3, 1.0] } else { [0.35, 0.65, 1.0, 1.0] } });
        }
        if b.banner_t > 0.0 && !b.banner.is_empty() {
            let bw = 20.0 + b.banner.len() as f32 * 7.0;
            v.push(UiItem::Window { x: (w - bw) / 2.0, y: 8.0, w: bw, h: 22.0 });
            text(v, (w - bw) / 2.0 + 10.0, 12.0, b.banner.clone(), 12.0, WHITE);
        }
        match &b.menu {
            Menu::Command { actor, cur } => {
                let cmds = b.commands(*actor, &self.party);
                v.push(UiItem::Window { x: 160.0, y: 90.0 - 0.0, w: 104.0, h: 14.0 + cmds.len() as f32 * 17.0 });
                for (i, (name, _)) in cmds.iter().enumerate() {
                    text(v, 186.0, 98.0 + i as f32 * 17.0, *name, 12.0, WHITE);
                }
                v.push(UiItem::Cursor { x: 168.0, y: 98.0 + *cur as f32 * 17.0 });
            }
            Menu::Magic { actor, cur } => {
                let l = b.spell_list(*actor, &self.party);
                v.push(UiItem::Window { x: 160.0, y: 90.0, w: 140.0, h: 14.0 + l.len() as f32 * 17.0 });
                for (i, s) in l.iter().enumerate() {
                    let ok = b.heroes[*actor].mp >= s.mp();
                    text(v, 186.0, 98.0 + i as f32 * 17.0, format!("{:<6}{:>3}", s.name(), s.mp()), 12.0, if ok { WHITE } else { GREY });
                }
                v.push(UiItem::Cursor { x: 168.0, y: 98.0 + *cur as f32 * 17.0 });
            }
            Menu::Items { cur, .. } => {
                let l = b.item_list(&self.party);
                v.push(UiItem::Window { x: 160.0, y: 90.0, w: 140.0, h: 14.0 + l.len() as f32 * 17.0 });
                for (i, it) in l.iter().enumerate() {
                    text(v, 186.0, 98.0 + i as f32 * 17.0, format!("{:<7}x{}", it.name(), self.party.count(*it)), 12.0, WHITE);
                }
                v.push(UiItem::Cursor { x: 168.0, y: 98.0 + *cur as f32 * 17.0 });
            }
            Menu::Target { cur, allies, .. } => {
                let who = (*allies, *cur);
                let (x, y) = draw::who_pos(b, who);
                let (_, h) = draw::who_size(b, who);
                v.push(UiItem::Cursor { x: x - 6.0, y: y - h - 14.0 });
                let name = b.who(who).name;
                let bw = 24.0 + name.len() as f32 * 7.0;
                v.push(UiItem::Window { x: (w - bw) / 2.0, y: 8.0, w: bw, h: 22.0 });
                text(v, (w - bw) / 2.0 + 12.0, 12.0, name, 12.0, GOLD);
            }
            Menu::None => {}
        }
        for f in &b.floats {
            let (x, y) = draw::who_pos(b, f.who);
            let (_, h) = draw::who_size(b, f.who);
            let rise = (f.t * 36.0).min(18.0) - (f.t * 3.0).sin().abs() * 3.0;
            let col = match f.kind {
                FloatKind::Damage => WHITE,
                FloatKind::Crit => GOLD,
                FloatKind::Heal => GREEN,
                FloatKind::Mp => BLUE,
                FloatKind::Miss => GREY,
            };
            let a = (1.1 - f.t).clamp(0.0, 1.0);
            text(v, x - 10.0, y - h * 0.6 - rise, f.text.clone(), if f.kind == FloatKind::Crit { 18.0 } else { 15.0 }, [col[0], col[1], col[2], a.min(1.0)]);
        }
        match &b.outcome {
            Some(Outcome::Victory { exp, gil }) => {
                v.push(UiItem::Window { x: 140.0, y: 60.0, w: 200.0, h: 54.0 });
                text(v, 168.0, 68.0, "VICTORY", 16.0, GOLD);
                text(v, 154.0, 92.0, format!("{exp} EXP   {gil} gil"), 11.0, WHITE);
            }
            Some(Outcome::Fled) => {
                v.push(UiItem::Window { x: 160.0, y: 60.0, w: 160.0, h: 28.0 });
                text(v, 180.0, 66.0, "Got away safely!", 12.0, WHITE);
            }
            Some(Outcome::Defeat) => {}
            None => {}
        }
    }
}

impl Default for Game {
    fn default() -> Self {
        Game::new()
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    fn ok() -> Input {
        Input { ok: true, ..Default::default() }
    }
    fn hold(dx: i32, dy: i32) -> Input {
        Input { dx, dy, ..Default::default() }
    }
    fn run(g: &mut Game, secs: f32, inp: Input) {
        for _ in 0..(secs * 60.0) as usize {
            g.step(1.0 / 60.0, &inp);
        }
    }
    /// Press OK until the dialog is over (the text types out first).
    fn skip_dialog(g: &mut Game) {
        for _ in 0..40 {
            if g.scene != Scene::Dialog {
                return;
            }
            run(g, 1.5, Input::default());
            g.step(1.0 / 60.0, &ok());
        }
        panic!("dialog never ended");
    }
    fn at(g: &mut Game, id: MapId, tile: (i32, i32), face: Face) {
        g.teleport(id, tile);
        g.face = face;
    }

    #[test]
    fn the_game_opens_with_a_short_prologue() {
        let mut g = Game::new();
        assert_eq!(g.scene, Scene::Dialog);
        skip_dialog(&mut g);
        assert_eq!(g.scene, Scene::Field);
        assert_eq!(g.map.id, MapId::Town);
    }

    #[test]
    fn dialog_text_types_out_and_ok_completes_it_first() {
        let mut g = Game::new();
        run(&mut g, 0.1, Input::default());
        let early = plain(&g.ui());
        g.step(1.0 / 60.0, &ok());
        let full = plain(&g.ui());
        assert!(full.len() > early.len(), "ok shows the whole page at once");
        assert!(full.contains("Lantern Quay"));
    }

    #[test]
    fn you_walk_but_not_through_buildings_water_or_people() {
        let mut g = Game::new();
        skip_dialog(&mut g);
        let (x0, y0) = (g.px, g.py);
        run(&mut g, 0.5, hold(1, 0));
        assert!(g.px > x0 + 20.0 && (g.py - y0).abs() < 0.1, "walked east");
        // the shop is solid: walk into it from the door side
        at(&mut g, MapId::Town, (6, 10), Face::Up);
        run(&mut g, 2.0, hold(0, -1));
        assert!(g.tile().1 >= 10, "stopped at the wall, tile {:?}", g.tile());
        // the elder blocks the tile he stands on
        at(&mut g, MapId::Town, (21, 13), Face::Up);
        run(&mut g, 2.0, hold(0, -1));
        assert!(g.tile().1 >= 12, "stopped below the elder, tile {:?}", g.tile());
        // the harbour
        at(&mut g, MapId::Town, (5, 3), Face::Up);
        run(&mut g, 2.0, hold(0, -1));
        assert!(g.tile().1 >= 3);
    }

    #[test]
    fn the_quest_chain_elder_pass_gate_road() {
        let mut g = Game::new();
        skip_dialog(&mut g);
        // the gate is shut at first
        at(&mut g, MapId::Town, (19, 27), Face::Down);
        run(&mut g, 1.0, hold(0, 1));
        assert_eq!(g.scene, Scene::Dialog);
        assert!(g.dialog.as_ref().unwrap().pages[0].contains("Elder"));
        skip_dialog(&mut g);
        assert_eq!(g.map.id, MapId::Town);
        // the elder
        at(&mut g, MapId::Town, (21, 12), Face::Up);
        g.step(1.0 / 60.0, &ok());
        assert_eq!(g.scene, Scene::Dialog);
        assert!(g.flags.elder);
        skip_dialog(&mut g);
        // still no pass
        at(&mut g, MapId::Town, (19, 27), Face::Down);
        run(&mut g, 1.0, hold(0, 1));
        assert!(g.dialog.as_ref().unwrap().pages[0].contains("pass"));
        skip_dialog(&mut g);
        // buy the pass at the booth
        at(&mut g, MapId::Town, (19, 18), Face::Up);
        g.step(1.0 / 60.0, &ok());
        assert!(g.dialog.as_ref().unwrap().choice.is_some());
        let gil = g.party.gil;
        run(&mut g, 3.0, Input::default());
        g.step(1.0 / 60.0, &ok()); // yes
        assert!(g.flags.pass);
        assert_eq!(g.party.gil, gil - PASS_PRICE);
        skip_dialog(&mut g);
        // and now the gate opens onto the road
        at(&mut g, MapId::Town, (19, 27), Face::Down);
        run(&mut g, 2.0, hold(0, 1));
        assert_eq!(g.map.id, MapId::Road, "scene {:?}", g.scene);
        assert!(g.fade < 0.2 || g.fade_dir <= 0.0);
    }

    #[test]
    fn you_cannot_buy_what_you_cannot_afford_and_the_inn_heals() {
        let mut g = Game::new();
        skip_dialog(&mut g);
        g.party.gil = 10;
        at(&mut g, MapId::Town, (19, 18), Face::Up);
        g.step(1.0 / 60.0, &ok());
        run(&mut g, 3.0, Input::default());
        g.step(1.0 / 60.0, &ok());
        assert!(!g.flags.pass && g.party.gil == 10);
        skip_dialog(&mut g);
        // shop
        at(&mut g, MapId::Town, (6, 10), Face::Up);
        g.step(1.0 / 60.0, &ok());
        assert_eq!(g.scene, Scene::Shop);
        g.step(1.0 / 60.0, &ok());
        assert!(g.shop_msg.contains("afford"), "{}", g.shop_msg);
        g.party.gil = 100;
        let potions = g.party.count(Item::Potion);
        g.step(1.0 / 60.0, &ok());
        assert_eq!(g.party.count(Item::Potion), potions + 1);
        assert_eq!(g.party.gil, 80);
        g.step(1.0 / 60.0, &Input { cancel: true, ..Default::default() });
        assert_eq!(g.scene, Scene::Field);
        // inn
        g.party.heroes[0].hp = 3;
        at(&mut g, MapId::Town, (32, 10), Face::Up);
        g.step(1.0 / 60.0, &ok());
        run(&mut g, 3.0, Input::default());
        g.step(1.0 / 60.0, &ok());
        assert_eq!(g.party.heroes[0].hp, g.party.heroes[0].max_hp());
        assert_eq!(g.party.gil, 50);
    }

    #[test]
    fn the_road_has_wild_monsters_and_a_fight_runs_to_victory_and_rewards() {
        let mut g = Game::new();
        skip_dialog(&mut g);
        g.flags.elder = true;
        g.flags.pass = true;
        at(&mut g, MapId::Road, (8, 14), Face::Down);
        // wander the grass until something finds us
        let mut found = false;
        for i in 0..4000 {
            g.step(1.0 / 60.0, &hold(if (i / 120) % 2 == 0 { 1 } else { -1 }, 0));
            if g.scene == Scene::Intro {
                found = true;
                break;
            }
        }
        assert!(found, "no encounter on 66 seconds of grass");
        run(&mut g, 1.2, Input::default());
        assert_eq!(g.scene, Scene::Battle);
        let gil = g.party.gil;
        // knock out the monsters and finish
        for f in &mut g.battle.as_mut().unwrap().foes {
            f.hp = 0;
        }
        g.battle.as_mut().unwrap().step(0.0, &Input::default(), &mut g.party);
        // the finishing blow is normally an action: emulate its aftermath
        run(&mut g, 0.1, Input::default());
        let b = g.battle.as_mut().unwrap();
        b.outcome = Some(Outcome::Victory { exp: 30, gil: 25 });
        run(&mut g, 1.0, Input::default());
        g.step(1.0 / 60.0, &ok());
        assert_eq!(g.scene, Scene::Results);
        assert_eq!(g.party.gil, gil + 25);
        let lv = g.party.heroes[0].level;
        assert!(g.party.heroes.iter().all(|h| h.level >= lv));
        for _ in 0..8 {
            g.step(1.0 / 60.0, &ok());
        }
        assert_eq!(g.scene, Scene::Field);
        assert!(g.battle.is_none());
    }

    #[test]
    fn defeat_wakes_you_at_the_inn_with_half_the_gil() {
        let mut g = Game::new();
        skip_dialog(&mut g);
        at(&mut g, MapId::Road, (10, 15), Face::Down);
        g.party.gil = 100;
        g.start_battle(vec![Foe::DockRat], false);
        run(&mut g, 1.2, Input::default());
        g.battle.as_mut().unwrap().outcome = Some(Outcome::Defeat);
        run(&mut g, 1.0, Input::default());
        g.step(1.0 / 60.0, &ok());
        assert_eq!(g.scene, Scene::GameOver);
        g.step(1.0 / 60.0, &ok());
        run(&mut g, 1.0, Input::default());
        assert_eq!(g.map.id, MapId::Town);
        assert_eq!(g.party.gil, 50);
        assert_eq!(g.party.heroes[1].hp, g.party.heroes[1].max_hp());
    }

    #[test]
    fn the_cove_offers_the_boss_and_beating_it_finishes_the_demo() {
        let mut g = Game::new();
        skip_dialog(&mut g);
        at(&mut g, MapId::Road, (17, 41), Face::Down);
        g.step(1.0 / 60.0, &Input::default());
        assert_eq!(g.scene, Scene::Dialog);
        assert!(g.dialog.as_ref().unwrap().choice.unwrap().0 == Choice::FaceTheWyrm);
        // "No" lets you walk away and ask again later
        run(&mut g, 3.0, Input::default());
        g.step(1.0 / 60.0, &Input { left: true, ..Default::default() });
        g.step(1.0 / 60.0, &ok());
        assert_eq!(g.scene, Scene::Field);
        assert!(g.flags.declined);
        run(&mut g, 0.3, Input::default());
        assert_eq!(g.scene, Scene::Field, "declining does not nag");
        // now say yes
        at(&mut g, MapId::Road, (17, 41), Face::Down);
        g.flags.declined = false;
        g.step(1.0 / 60.0, &Input::default());
        run(&mut g, 3.0, Input::default());
        g.step(1.0 / 60.0, &ok());
        run(&mut g, 1.2, Input::default());
        assert_eq!(g.scene, Scene::Battle);
        assert!(g.battle.as_ref().unwrap().boss);
        g.battle.as_mut().unwrap().outcome = Some(Outcome::Victory { exp: 160, gil: 300 });
        run(&mut g, 1.0, Input::default());
        g.step(1.0 / 60.0, &ok());
        for _ in 0..4 {
            g.step(1.0 / 60.0, &ok());
        }
        assert!(g.flags.boss_dead && g.finished);
        assert_eq!(g.scene, Scene::Dialog);
        assert!(g.dialog.as_ref().unwrap().pages.iter().any(|p| p.contains("demo complete")));
        skip_dialog(&mut g);
        // no more monsters at the cove, and the elder is thankful
        assert_eq!(g.scene, Scene::Field);
        at(&mut g, MapId::Town, (21, 12), Face::Up);
        g.step(1.0 / 60.0, &ok());
        assert!(g.dialog.as_ref().unwrap().pages[0].contains("boats are home"));
    }

    #[test]
    fn the_field_menu_uses_items_on_the_party() {
        let mut g = Game::new();
        skip_dialog(&mut g);
        g.party.heroes[1].hp = 5;
        g.step(1.0 / 60.0, &Input { menu: true, ..Default::default() });
        assert_eq!(g.scene, Scene::Menu);
        g.step(1.0 / 60.0, &ok()); // Items
        g.step(1.0 / 60.0, &ok()); // Potion
        assert!(matches!(g.menu, MenuPage::Target(Item::Potion, _)));
        g.step(1.0 / 60.0, &Input { down: true, ..Default::default() });
        let potions = g.party.count(Item::Potion);
        g.step(1.0 / 60.0, &ok());
        assert_eq!(g.party.heroes[1].hp, 65);
        assert_eq!(g.party.count(Item::Potion), potions - 1);
        // using one on a healthy hero does nothing and costs nothing
        g.step(1.0 / 60.0, &Input { up: true, ..Default::default() });
        g.step(1.0 / 60.0, &ok());
        assert_eq!(g.party.count(Item::Potion), potions - 1);
        g.step(1.0 / 60.0, &Input { menu: true, ..Default::default() });
        assert_eq!(g.scene, Scene::Field);
    }

    #[test]
    fn the_pictures_have_depth_and_the_windows_have_text() {
        let mut g = Game::new();
        skip_dialog(&mut g);
        let mut fb = Framebuffer::new(VIEW_W, VIEW_H);
        let spread = |fb: &Framebuffer| {
            let mut seen = std::collections::HashSet::new();
            for p in fb.pixels().iter().step_by(7) {
                seen.insert(*p);
            }
            seen.len()
        };
        g.render(&mut fb);
        assert!(spread(&fb) > 300, "field has {} colours", spread(&fb));
        at(&mut g, MapId::Road, (10, 15), Face::Down);
        g.start_battle(vec![Foe::DockRat, Foe::Wisp], false);
        run(&mut g, 1.2, Input::default());
        g.render(&mut fb);
        assert!(spread(&fb) > 300);
        run(&mut g, 4.0, Input::default());
        let ui = g.ui();
        let t = plain(&ui);
        assert!(t.contains("Dock Rat") && t.contains("Kess") && t.contains("Attack"), "{t}");
        assert!(ui.iter().any(|i| matches!(i, UiItem::Bar { .. })));
        assert!(ui.iter().any(|i| matches!(i, UiItem::Cursor { .. })));
    }
}
