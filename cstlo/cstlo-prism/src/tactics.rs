//! Tactics on the hex world, with battles that happen *in* the world instead of in an arena.
//!
//! There are two modes and one map:
//!
//! * **Explore.** Your units walk anywhere (a move can be up to `EXPLORE_BUDGET` movement). Enemies stand where
//!   they are. A move stops the moment an enemy notices you: it is within the enemy's `aggro` distance *and* it can
//!   see you (`HexWorld::line_of_sight`, so a hill hides you).
//! * **Battle.** The side whose phase it is moves and attacks, one unit at a time, spending `mp` (movement points;
//!   terrain costs differ) and one attack per unit per phase. There is no arena: the same terrain, and nothing
//!   stops a unit walking away. A battle ends when no engaged enemy is left (victory), when every player unit is
//!   farther than `ESCAPE_DISTANCE` from every engaged enemy at the end of your phase (escaped; they stay put),
//!   or when your last unit falls (defeat). Enemies that come within notice range of you while a battle is on are
//!   drawn in (`recruit`).
//!
//! Speed is the point of running: a unit with more movement than its pursuers gets away, and one with less is
//! caught. Everything is deterministic: damage varies by a seeded sequence, so the same moves give the same fight.
use crate::hex::*;
use crate::math::{v3, Vec3};
use crate::mesh::Mesh;
use crate::scene::{Light, Material, Node, Scene, Sky};
use std::collections::{HashMap, HashSet};

/// How far one move can go outside battle.
pub const EXPLORE_BUDGET: i32 = 14;
/// Farther than this from every engaged enemy at the end of your phase and the battle is over.
pub const ESCAPE_DISTANCE: i32 = 12;
/// Enemies this close to a unit that has just been noticed join the fight too.
pub const ALERT_RADIUS: i32 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Team {
    Player,
    Enemy,
}

impl Team {
    pub fn other(self) -> Team {
        match self {
            Team::Player => Team::Enemy,
            Team::Enemy => Team::Player,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Unit {
    pub id: usize,
    pub name: String,
    pub team: Team,
    pub hex: Hex,
    pub hp: i32,
    pub max_hp: i32,
    /// Movement points per phase.
    pub move_max: i32,
    pub mp: i32,
    /// Attack reach in hexes (1 = melee).
    pub range: i32,
    pub damage: i32,
    /// How far away an enemy unit notices a player unit it can see.
    pub aggro: i32,
    pub acted: bool,
    /// Part of the current battle (enemies only; players are always in).
    pub engaged: bool,
}

impl Unit {
    pub fn alive(&self) -> bool {
        self.hp > 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Explore,
    Battle { phase: Team, round: u32 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Moved { unit: usize, from: Hex, to: Hex, cost: i32 },
    Attacked { unit: usize, target: usize, damage: i32, killed: bool },
    BattleStarted { by: usize },
    Recruited { unit: usize },
    PhaseStarted { team: Team, round: u32 },
    Escaped,
    Victory,
    Defeat,
}

#[derive(Clone, Debug)]
pub struct Game {
    pub world: HexWorld,
    pub units: Vec<Unit>,
    pub mode: Mode,
    pub log: Vec<String>,
    rng: u32,
}

impl Game {
    pub fn new(world: HexWorld) -> Game {
        Game { rng: world.seed ^ 0x9E37_79B9, world, units: vec![], mode: Mode::Explore, log: vec![] }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_unit(&mut self, name: &str, team: Team, at: Hex, hp: i32, move_max: i32, range: i32, damage: i32, aggro: i32) -> usize {
        let id = self.units.len();
        self.units.push(Unit { id, name: name.into(), team, hex: at, hp, max_hp: hp, move_max, mp: move_max, range, damage, aggro, acted: false, engaged: team == Team::Player });
        id
    }

    pub fn unit(&self, id: usize) -> &Unit {
        &self.units[id]
    }

    pub fn unit_at(&self, h: Hex) -> Option<usize> {
        self.units.iter().find(|u| u.alive() && u.hex == h).map(|u| u.id)
    }

    pub fn living(&self, team: Team) -> Vec<usize> {
        self.units.iter().filter(|u| u.alive() && u.team == team).map(|u| u.id).collect()
    }

    pub fn in_battle(&self) -> bool {
        matches!(self.mode, Mode::Battle { .. })
    }

    /// Whose phase it is in battle (`Player` outside of battle, since you walk freely).
    pub fn phase(&self) -> Team {
        match self.mode {
            Mode::Battle { phase, .. } => phase,
            Mode::Explore => Team::Player,
        }
    }

    fn say(&mut self, s: String) {
        self.log.push(s);
    }

    fn roll(&mut self) -> u32 {
        self.rng = self.rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        self.rng >> 16
    }

    fn bodies_except(&self, id: usize) -> HashSet<Hex> {
        self.units.iter().filter(|u| u.alive() && u.id != id).map(|u| u.hex).collect()
    }

    /// Where unit `id` could go right now.
    pub fn reach(&self, id: usize) -> Reach {
        let u = &self.units[id];
        let budget = match self.mode {
            Mode::Explore => {
                if u.team == Team::Player {
                    EXPLORE_BUDGET
                } else {
                    0
                }
            }
            Mode::Battle { phase, .. } => {
                if u.team == phase && u.alive() {
                    u.mp
                } else {
                    0
                }
            }
        };
        self.world.reachable(u.hex, budget, &self.bodies_except(id))
    }

    /// Can `id` attack `target` from where it stands?
    pub fn can_attack(&self, id: usize, target: usize) -> bool {
        let (a, t) = (&self.units[id], &self.units[target]);
        a.alive() && t.alive() && a.team != t.team && a.hex.distance(t.hex) <= a.range && self.world.line_of_sight(a.hex, t.hex)
    }

    /// Enemies of `id` it could attack right now.
    pub fn targets(&self, id: usize) -> Vec<usize> {
        self.units.iter().filter(|t| self.can_attack(id, t.id)).map(|t| t.id).collect()
    }

    fn noticed_by(&self, enemy: usize) -> Option<usize> {
        let e = &self.units[enemy];
        self.units.iter().find(|p| p.alive() && p.team == Team::Player && e.hex.distance(p.hex) <= e.aggro && self.world.line_of_sight(e.hex, p.hex)).map(|p| p.id)
    }

    /// Start a battle (or draw more enemies into the one going on): idle enemies that notice a player unit join,
    /// and so do idle enemies close to one that did.
    fn recruit(&mut self, ev: &mut Vec<Event>) {
        let noticers: Vec<usize> = self.units.iter().filter(|u| u.alive() && u.team == Team::Enemy && !u.engaged).filter(|u| self.noticed_by(u.id).is_some()).map(|u| u.id).collect();
        if noticers.is_empty() {
            return;
        }
        let first = self.noticed_by(noticers[0]).unwrap_or(0);
        if !self.in_battle() {
            for u in &mut self.units {
                u.mp = u.move_max;
                u.acted = false;
            }
            self.mode = Mode::Battle { phase: Team::Player, round: 1 };
            ev.push(Event::BattleStarted { by: noticers[0] });
            self.say(format!("{} spots {}: battle!", self.units[noticers[0]].name, self.units[first].name));
        }
        let mut joined: Vec<usize> = noticers.clone();
        for u in &self.units {
            if u.alive() && u.team == Team::Enemy && !u.engaged && !joined.contains(&u.id) && noticers.iter().any(|&n| self.units[n].hex.distance(u.hex) <= ALERT_RADIUS) {
                joined.push(u.id);
            }
        }
        for id in joined {
            self.units[id].engaged = true;
            // one that joins mid-phase has not had its turn yet
            self.units[id].mp = self.units[id].move_max;
            self.units[id].acted = false;
            if !matches!(ev.last(), Some(Event::BattleStarted { by }) if *by == id) {
                ev.push(Event::Recruited { unit: id });
            }
        }
    }

    /// Walk a player unit (in Explore, or in your phase) to `to`. Returns what happened; the walk stops early if
    /// an enemy notices you on the way.
    pub fn move_unit(&mut self, id: usize, to: Hex) -> Result<Vec<Event>, String> {
        if id >= self.units.len() || !self.units[id].alive() {
            return Err("no such unit".into());
        }
        let u = &self.units[id];
        match self.mode {
            Mode::Explore if u.team != Team::Player => return Err("enemies stand still while you are not fighting".into()),
            Mode::Battle { phase, .. } if u.team != phase => return Err(format!("it is not {:?}'s phase", u.team)),
            _ => {}
        }
        if let Some(other) = self.unit_at(to) {
            if other != id {
                return Err("that hex is taken".into());
            }
        }
        let reach = self.reach(id);
        let path = reach.path_to(to).ok_or("cannot get there")?;
        if path.is_empty() {
            return Ok(vec![]);
        }
        let from = self.units[id].hex;
        let mut ev = vec![];
        let mut spent = 0;
        let mut at = from;
        for step in path {
            spent += self.world.step_cost(at, step).unwrap_or(1);
            at = step;
            self.units[id].hex = at;
            if !self.in_battle() && self.units[id].team == Team::Player {
                let mut started = vec![];
                self.recruit(&mut started);
                if !started.is_empty() {
                    ev.push(Event::Moved { unit: id, from, to: at, cost: spent });
                    ev.extend(started);
                    return Ok(ev);
                }
            }
        }
        if self.in_battle() {
            self.units[id].mp -= spent;
        }
        ev.insert(0, Event::Moved { unit: id, from, to: at, cost: spent });
        if self.in_battle() && self.units[id].team == Team::Player {
            self.recruit(&mut ev);
        }
        Ok(ev)
    }

    /// Step one hex in direction `dir` (an index into `DIRS`).
    pub fn move_dir(&mut self, id: usize, dir: usize) -> Result<Vec<Event>, String> {
        let to = self.units.get(id).ok_or("no such unit")?.hex.neighbor(dir);
        self.move_unit(id, to)
    }

    /// Go for an enemy: attack it from where you stand if you can, otherwise walk to the cheapest hex you can reach
    /// that you could attack it from (in battle), or as close as you can get (outside battle), and attack from
    /// there. The walk comes first, so the whole thing may be cut short by the fight starting.
    pub fn attack_or_approach(&mut self, id: usize, target: usize) -> Result<Vec<Event>, String> {
        if id >= self.units.len() || target >= self.units.len() || !self.units[target].alive() || self.units[id].team == self.units[target].team {
            return Err("not an enemy".into());
        }
        let mut ev = vec![];
        if self.in_battle() && !self.can_attack(id, target) {
            let reach = self.reach(id);
            let th = self.units[target].hex;
            let range = self.units[id].range;
            let spot = reach.cost.iter().filter(|&(&h, _)| h.distance(th) <= range && self.world.line_of_sight(h, th)).min_by_key(|&(&h, &c)| (c, h)).map(|(&h, _)| h);
            let Some(spot) = spot else { return Err("cannot get in range".into()) };
            ev.extend(self.move_unit(id, spot)?);
        } else if !self.in_battle() {
            let reach = self.reach(id);
            let th = self.units[target].hex;
            let (best, _) = reach.cost.iter().min_by_key(|&(&h, &c)| (h.distance(th), c, h)).map(|(&h, &c)| (h, c)).ok_or("no way")?;
            if best != self.units[id].hex {
                ev.extend(self.move_unit(id, best)?);
            }
            return Ok(ev);
        }
        if self.in_battle() && self.units[id].alive() {
            ev.extend(self.attack(id, target)?);
        }
        Ok(ev)
    }

    fn damage_for(&mut self, a: usize, t: usize) -> i32 {
        let (ua, ut) = (&self.units[a], &self.units[t]);
        let (la, lt) = (self.world.tile(ua.hex).level, self.world.tile(ut.hex).level);
        let high = if la >= lt + 2 { 1 } else { 0 };
        let cover = if self.world.tile(ut.hex).kind == Kind::Forest { 1 } else { 0 };
        let base = ua.damage;
        let swing = (self.roll() % 3) as i32 - 1;
        (base + swing + high - cover).max(1)
    }

    /// Attack with unit `id` (once a phase, in battle).
    pub fn attack(&mut self, id: usize, target: usize) -> Result<Vec<Event>, String> {
        let Mode::Battle { phase, .. } = self.mode else { return Err("no battle".into()) };
        if id >= self.units.len() || target >= self.units.len() {
            return Err("no such unit".into());
        }
        if self.units[id].team != phase {
            return Err("not this unit's phase".into());
        }
        if self.units[id].acted {
            return Err("already attacked this phase".into());
        }
        if !self.can_attack(id, target) {
            return Err("out of range or no line of sight".into());
        }
        let dmg = self.damage_for(id, target);
        self.units[target].hp -= dmg;
        self.units[id].acted = true;
        let killed = !self.units[target].alive();
        let line = format!("{} hits {} for {}{}", self.units[id].name, self.units[target].name, dmg, if killed { " and defeats it" } else { "" });
        self.say(line);
        let mut ev = vec![Event::Attacked { unit: id, target, damage: dmg, killed }];
        self.check_end(&mut ev);
        Ok(ev)
    }

    fn check_end(&mut self, ev: &mut Vec<Event>) {
        if !self.in_battle() {
            return;
        }
        if !self.units.iter().any(|u| u.alive() && u.team == Team::Enemy && u.engaged) {
            self.finish(ev, Event::Victory, "victory");
        } else if self.living(Team::Player).is_empty() {
            self.finish(ev, Event::Defeat, "defeat");
        }
    }

    fn finish(&mut self, ev: &mut Vec<Event>, e: Event, why: &str) {
        self.mode = Mode::Explore;
        for u in &mut self.units {
            u.engaged = u.team == Team::Player;
            u.mp = u.move_max;
            u.acted = false;
        }
        ev.push(e);
        self.say(why.into());
    }

    /// End the player phase: if every player unit is far enough from the engaged enemies the battle ends
    /// (escaped); otherwise the enemy phase runs and the next player phase begins.
    pub fn end_phase(&mut self) -> Result<Vec<Event>, String> {
        let Mode::Battle { phase: Team::Player, round } = self.mode else { return Err("not your phase".into()) };
        let mut ev = vec![];
        let engaged: Vec<usize> = self.units.iter().filter(|u| u.alive() && u.team == Team::Enemy && u.engaged).map(|u| u.id).collect();
        let players = self.living(Team::Player);
        if players.iter().all(|&p| engaged.iter().all(|&e| self.units[p].hex.distance(self.units[e].hex) > ESCAPE_DISTANCE)) {
            self.finish(&mut ev, Event::Escaped, "escaped");
            return Ok(ev);
        }
        self.mode = Mode::Battle { phase: Team::Enemy, round };
        ev.push(Event::PhaseStarted { team: Team::Enemy, round });
        for &e in &engaged {
            self.units[e].mp = self.units[e].move_max;
            self.units[e].acted = false;
        }
        for e in engaged {
            if !self.units[e].alive() || !self.in_battle() {
                continue;
            }
            self.enemy_turn(e, &mut ev);
        }
        if self.in_battle() {
            self.mode = Mode::Battle { phase: Team::Player, round: round + 1 };
            for u in &mut self.units {
                if u.team == Team::Player {
                    u.mp = u.move_max;
                    u.acted = false;
                }
            }
            ev.push(Event::PhaseStarted { team: Team::Player, round: round + 1 });
        }
        Ok(ev)
    }

    /// One enemy's turn: attack if it can already, otherwise move to the best hex it can reach (one it can attack
    /// from if there is one, else the one closest to its target) and attack from there.
    fn enemy_turn(&mut self, id: usize, ev: &mut Vec<Event>) {
        let players = self.living(Team::Player);
        let me = self.units[id].hex;
        let Some(&target) = players.iter().min_by_key(|&&p| (self.units[p].hex.distance(me), p)) else { return };
        if !self.can_attack(id, target) {
            let reach = self.reach(id);
            let range = self.units[id].range;
            let th = self.units[target].hex;
            let mut best: Option<(i32, i32, Hex)> = None;
            for (&h, &cost) in &reach.cost {
                let attackable = h.distance(th) <= range && self.world.line_of_sight(h, th);
                // prefer hexes it can attack from (cheapest first), otherwise get as close as possible
                let key = if attackable { (0, cost) } else { (1 + h.distance(th), cost) };
                if best.is_none_or(|(a, b, bh)| (key.0, key.1, h) < (a, b, bh)) {
                    best = Some((key.0, key.1, h));
                }
            }
            if let Some((_, _, h)) = best {
                if h != me {
                    if let Ok(mut e) = self.move_unit(id, h) {
                        ev.append(&mut e);
                    }
                }
            }
        }
        // after moving, hit whoever is in reach (the original target if it still can be, else anyone)
        let victim = if self.can_attack(id, target) { Some(target) } else { self.targets(id).first().copied() };
        if let Some(v) = victim {
            if let Ok(mut e) = self.attack(id, v) {
                ev.append(&mut e);
            }
        }
    }

    // ----------------------------------------------------------------------------------------- drawing

    /// The part of the scene that stays the same while you play: sky, light, fog and the columns around `focus`.
    pub fn base_scene(&self, focus: Hex, radius: i32) -> (Scene, Base) {
        let mut s = Scene::default();
        s.sky = Sky { zenith: [0.28, 0.5, 0.88], horizon: [0.78, 0.86, 0.95], ground: [0.78, 0.86, 0.95], sun: v3(-0.5, 0.5, -0.3) };
        s.ambient = [0.5, 0.52, 0.58];
        s.lights.push(Light::Directional { dir: v3(0.45, -0.75, 0.35), color: [1.0, 0.94, 0.82] });
        s.fog = Some(crate::scene::Fog { color: [0.78, 0.86, 0.95], start: radius as f32 * self.world.size * 1.1, end: radius as f32 * self.world.size * 1.7 });
        let mi = s.add_mesh(self.world.region_mesh(focus, radius));
        let mat = s.add_material(Material::color(1.0, 1.0, 1.0));
        s.add_node(Node::new("hexes", mi, mat));
        let base = Base { meshes: s.meshes.len(), materials: s.materials.len(), nodes: s.nodes.len(), centre: focus, radius };
        (s, base)
    }

    /// Replace everything after the base with the overlays and units for this moment.
    pub fn decorate(&self, s: &mut Scene, base: &Base, view: &View) {
        s.meshes.truncate(base.meshes);
        s.materials.truncate(base.materials);
        s.nodes.truncate(base.nodes);
        let (focus, radius) = (base.centre, base.radius);
        let overlay = |s: &mut Scene, name: &str, hexes: &[Hex], col: [f32; 3], alpha: f32, inset: f32| {
            let hexes: Vec<Hex> = hexes.iter().copied().filter(|h| h.distance(focus) <= radius).collect();
            if hexes.is_empty() {
                return;
            }
            let mesh = s.add_mesh(self.world.highlight_mesh(&hexes, col, inset));
            let m = s.add_material(Material { color: col, unlit: true, alpha, double_sided: true, ..Default::default() });
            s.add_node(Node::new(name, mesh, m));
        };
        overlay(s, "reach", &view.reach, [0.35, 0.6, 1.0], 0.2, 0.84);
        overlay(s, "targets", &view.targets, [1.0, 0.2, 0.15], 0.6, 0.9);
        overlay(s, "path", &view.path, [1.0, 0.85, 0.2], 0.85, 0.5);
        overlay(s, "cursor", &view.cursor.into_iter().collect::<Vec<_>>(), [1.0, 1.0, 1.0], 0.55, 0.95);
        let body = s.add_mesh(Mesh::cylinder(0.3 * self.world.size, 0.7, 10));
        let head = s.add_mesh(Mesh::sphere(0.22 * self.world.size, 10, 7));
        for u in self.units.iter().filter(|u| u.alive() && u.hex.distance(focus) <= radius + 4) {
            let col = match (u.team, u.engaged && self.in_battle()) {
                (Team::Player, _) => [0.2, 0.45, 0.95],
                (Team::Enemy, true) => [0.9, 0.2, 0.18],
                (Team::Enemy, false) => [0.75, 0.45, 0.3],
            };
            let m = s.add_material(Material::color(col[0], col[1], col[2]));
            let hm = s.add_material(Material::color(0.95, 0.8, 0.65));
            let at = view.positions.get(&u.id).copied().unwrap_or_else(|| self.world.top(u.hex));
            s.add_node(Node::new(&u.name, body, m).at(at + v3(0.0, 0.35, 0.0)));
            s.add_node(Node::new(&u.name, head, hm).at(at + v3(0.0, 0.92, 0.0)));
            if view.selected == Some(u.id) {
                let sel = s.add_mesh(self.world.highlight_mesh(&[u.hex], [1.0, 1.0, 0.3], 1.0));
                let sm = s.add_material(Material::glow(1.0, 0.95, 0.3));
                s.add_node(Node::new("selected", sel, sm).at(v3(0.0, 0.01, 0.0)));
            }
        }
    }

    /// A whole scene in one go (the world around `focus`, the units, optional overlays).
    pub fn scene(&self, focus: Hex, radius: i32, view: &View) -> Scene {
        let (mut s, base) = self.base_scene(focus, radius);
        self.decorate(&mut s, &base, view);
        s
    }

    /// Put the camera `dist` metres from `focus`, looking at it from compass `yaw` and `pitch` (radians, negative
    /// looks down).
    pub fn frame(&self, scene: &mut Scene, focus: Hex, dist: f32, yaw: f32, pitch: f32) {
        Game::frame_at(scene, self.world.top(focus), dist, yaw, pitch);
    }

    /// Like `frame`, looking at any point.
    pub fn frame_at(scene: &mut Scene, target: Vec3, dist: f32, yaw: f32, pitch: f32) {
        let dir = v3(-yaw.sin() * pitch.cos(), pitch.sin(), -yaw.cos() * pitch.cos());
        scene.camera.pos = target - dir * dist;
        scene.camera.yaw = yaw;
        scene.camera.pitch = pitch;
        scene.camera.far = dist * 6.0 + 100.0;
    }
}

/// What `base_scene` made, so `decorate` can drop everything after it and start again.
#[derive(Clone, Copy, Debug)]
pub struct Base {
    pub meshes: usize,
    pub materials: usize,
    pub nodes: usize,
    pub centre: Hex,
    pub radius: i32,
}

/// What to draw on top of the world.
#[derive(Clone, Debug, Default)]
pub struct View {
    pub reach: Vec<Hex>,
    pub targets: Vec<Hex>,
    pub path: Vec<Hex>,
    pub cursor: Option<Hex>,
    pub selected: Option<usize>,
    /// Where to draw a unit instead of the middle of its hex (for gliding between hexes).
    pub positions: HashMap<usize, Vec3>,
}

impl View {
    /// The usual overlays for a selected unit: where it can go and whom it can hit from where it stands.
    pub fn for_unit(game: &Game, id: usize) -> View {
        let reach = game.reach(id).hexes().into_iter().filter(|h| *h != game.units[id].hex).collect();
        let targets = game.targets(id).into_iter().map(|t| game.units[t].hex).collect();
        View { reach, targets, selected: Some(id), ..Default::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arena(radius: i32) -> Game {
        let mut w = HexWorld::new(3);
        w.fill_disc(hex(0, 0), radius, Tile { level: 4, kind: Kind::Grass });
        Game::new(w)
    }

    #[test]
    fn walking_up_to_an_enemy_starts_a_battle_and_stops_the_walk() {
        let mut g = arena(30);
        let hero = g.add_unit("Hero", Team::Player, hex(0, 0), 20, 6, 1, 5, 0);
        let orc = g.add_unit("Orc", Team::Enemy, hex(10, 0), 12, 4, 1, 4, 5);
        let ev = g.move_unit(hero, hex(9, 0)).unwrap();
        // the orc notices at distance 5: hero at (5,0) -> stops there
        assert!(ev.iter().any(|e| matches!(e, Event::BattleStarted { by } if *by == orc)));
        assert_eq!(g.unit(hero).hex, hex(5, 0), "the walk stopped where the orc noticed");
        assert!(g.in_battle());
        assert_eq!(g.phase(), Team::Player);
        assert!(g.unit(orc).engaged);
    }

    #[test]
    fn a_hill_between_you_hides_you() {
        let mut g = arena(30);
        let hero = g.add_unit("Hero", Team::Player, hex(0, 0), 20, 6, 1, 5, 0);
        g.add_unit("Orc", Team::Enemy, hex(8, 0), 12, 4, 1, 4, 8);
        // a tall ridge across the middle, not wide enough to stop a walk round
        for r in -3..=3 {
            g.world.set(hex(4, r), Tile { level: 10, kind: Kind::Rock });
        }
        assert!(!g.world.line_of_sight(hex(0, 0), hex(8, 0)));
        let ev = g.move_unit(hero, hex(2, 0)).unwrap();
        assert!(!g.in_battle(), "unseen: {ev:?}");
        // stepping out to where the ridge ends and the orc sees you gives you away
        g.move_unit(hero, hex(5, -4)).unwrap();
        assert!(g.in_battle());
    }

    #[test]
    fn your_phase_moves_and_attacks_once_and_winning_ends_the_battle() {
        let mut g = arena(30);
        let hero = g.add_unit("Hero", Team::Player, hex(0, 0), 20, 6, 1, 20, 0);
        let orc = g.add_unit("Orc", Team::Enemy, hex(5, 0), 8, 4, 1, 4, 6);
        g.move_unit(hero, hex(0, 1)).unwrap();
        assert!(g.in_battle());
        let spent = g.unit(hero).mp;
        assert_eq!(spent, 6, "the move that began the battle did not cost this phase's movement");
        assert!(g.attack(hero, orc).is_err(), "out of reach");
        g.move_unit(hero, hex(4, 0)).unwrap();
        assert_eq!(g.unit(hero).mp, 6 - 4);
        assert!(g.move_unit(hero, hex(-6, 0)).is_err(), "not enough movement");
        assert!(g.move_unit(hero, hex(5, 0)).is_err(), "occupied");
        let ev = g.attack(hero, orc).unwrap();
        assert!(matches!(ev[0], Event::Attacked { killed: true, .. }));
        assert!(ev.contains(&Event::Victory));
        assert!(!g.in_battle());
        assert!(g.attack(hero, orc).is_err());
    }

    #[test]
    fn the_enemy_phase_chases_and_hits() {
        let mut g = arena(30);
        let hero = g.add_unit("Hero", Team::Player, hex(0, 0), 30, 5, 1, 3, 0);
        let orc = g.add_unit("Orc", Team::Enemy, hex(6, 0), 12, 5, 1, 4, 7);
        g.move_unit(hero, hex(0, 1)).unwrap();
        assert!(g.in_battle());
        let ev = g.end_phase().unwrap();
        assert!(g.unit(orc).hex.distance(g.unit(hero).hex) <= 1, "it closed in");
        assert!(ev.iter().any(|e| matches!(e, Event::Attacked { unit, target, .. } if *unit == orc && *target == hero)));
        assert!(g.unit(hero).hp < 30);
        assert_eq!(g.mode, Mode::Battle { phase: Team::Player, round: 2 });
        assert!(g.move_unit(orc, hex(0, 0)).is_err(), "not the enemy's phase");
        assert_eq!(g.unit(hero).mp, 5, "refreshed");
    }

    #[test]
    fn a_ranged_enemy_stops_to_shoot_and_a_dead_party_is_defeat() {
        let mut g = arena(30);
        let hero = g.add_unit("Hero", Team::Player, hex(0, 0), 3, 5, 1, 3, 0);
        let archer = g.add_unit("Archer", Team::Enemy, hex(8, 0), 10, 4, 4, 9, 9);
        g.move_unit(hero, hex(0, 1)).unwrap();
        assert!(g.in_battle());
        let ev = g.end_phase().unwrap();
        let d = g.unit(archer).hex.distance(g.unit(hero).hex);
        assert!((2..=4).contains(&d) || ev.contains(&Event::Defeat), "it shoots from range, not point blank: {d}");
        assert!(ev.contains(&Event::Defeat));
        assert!(!g.in_battle());
    }

    #[test]
    fn you_can_run_from_slower_enemies_but_not_from_faster_ones() {
        for (enemy_move, escapes) in [(3, true), (9, false)] {
            let mut g = arena(80);
            let hero = g.add_unit("Hero", Team::Player, hex(0, 0), 99, 6, 1, 3, 0);
            g.add_unit("Brute", Team::Enemy, hex(6, 0), 50, enemy_move, 1, 1, 7);
            g.move_unit(hero, hex(0, 1)).unwrap();
            assert!(g.in_battle());
            let mut escaped = false;
            for _ in 0..8 {
                // run directly away
                let from = g.unit(hero).hex;
                let reach = g.reach(hero);
                let far = reach.hexes().into_iter().max_by_key(|h| (h.distance(hex(6, 0)), -reach.cost[h])).unwrap();
                if far != from {
                    g.move_unit(hero, far).unwrap();
                }
                let ev = g.end_phase().unwrap();
                if ev.contains(&Event::Escaped) {
                    escaped = true;
                    break;
                }
                if !g.in_battle() {
                    break;
                }
            }
            assert_eq!(escaped, escapes, "enemy move {enemy_move}");
            assert_eq!(g.in_battle(), !escapes);
        }
    }

    #[test]
    fn enemies_who_come_near_join_and_an_escaped_enemy_does_not_come_back_by_itself() {
        let mut g = arena(60);
        let hero = g.add_unit("Hero", Team::Player, hex(0, 0), 40, 6, 1, 3, 0);
        let a = g.add_unit("A", Team::Enemy, hex(6, 0), 20, 2, 1, 2, 7);
        let b = g.add_unit("B", Team::Enemy, hex(8, 1), 20, 2, 1, 2, 3); // does not see the hero, but is next to A
        let far = g.add_unit("Far", Team::Enemy, hex(-20, 0), 20, 2, 1, 2, 6);
        g.move_unit(hero, hex(0, 1)).unwrap();
        assert!(g.unit(a).engaged && g.unit(b).engaged && !g.unit(far).engaged);
        for _ in 0..5 {
            let reach = g.reach(hero);
            let away = reach.hexes().into_iter().filter(|h| h.distance(hex(-20, 0)) > 10).max_by_key(|h| h.distance(hex(6, 0))).unwrap();
            if away != g.unit(hero).hex {
                g.move_unit(hero, away).unwrap();
            }
            let ev = g.end_phase().unwrap();
            if ev.contains(&Event::Escaped) {
                break;
            }
        }
        assert!(!g.in_battle(), "got away");
        assert!(g.units.iter().filter(|u| u.team == Team::Enemy).all(|u| !u.engaged));
        let before: Vec<Hex> = g.units.iter().map(|u| u.hex).collect();
        g.move_unit(hero, g.unit(hero).hex).unwrap();
        assert_eq!(before, g.units.iter().map(|u| u.hex).collect::<Vec<_>>(), "enemies stand still outside battle");
    }

    #[test]
    fn high_ground_and_cover_change_the_damage_and_the_fight_is_repeatable() {
        let run = |high: bool, cover: bool| {
            let mut g = arena(30);
            g.world.set(hex(0, 0), Tile { level: if high { 7 } else { 4 }, kind: Kind::Grass });
            g.world.set(hex(2, 0), Tile { level: 4, kind: if cover { Kind::Forest } else { Kind::Grass } });
            let a = g.add_unit("A", Team::Player, hex(0, 0), 20, 6, 3, 5, 0);
            let b = g.add_unit("B", Team::Enemy, hex(2, 0), 999, 4, 1, 1, 0);
            g.move_unit(a, hex(0, 0)).unwrap();
            g.mode = Mode::Battle { phase: Team::Player, round: 1 };
            g.units[b].engaged = true;
            let mut total = 0;
            for _ in 0..30 {
                g.units[a].acted = false;
                let hp = g.unit(b).hp;
                g.attack(a, b).unwrap();
                total += hp - g.unit(b).hp;
            }
            total
        };
        let (plain, high, cover) = (run(false, false), run(true, false), run(false, true));
        assert_eq!(plain + 30, high);
        assert_eq!(plain - 30, cover);
        assert_eq!(run(false, false), plain, "same seed, same fight");
        assert!(plain > 30 * 3 && plain < 30 * 7);
    }

    #[test]
    fn scene_draws_the_world_units_and_overlays() {
        let mut g = arena(20);
        let hero = g.add_unit("Hero", Team::Player, hex(0, 0), 20, 6, 1, 5, 0);
        g.add_unit("Orc", Team::Enemy, hex(3, 0), 12, 4, 1, 4, 0);
        let v = View::for_unit(&g, hero);
        assert!(v.reach.len() > 30);
        let mut s = g.scene(hex(0, 0), 8, &v);
        g.frame(&mut s, hex(0, 0), 14.0, 0.0, -0.8);
        assert!(s.nodes.len() >= 7, "{}", s.nodes.len());
        let mut fb = cstlo::render::Framebuffer::new(64, 36);
        crate::Renderer::default().render(&s, &mut fb);
        let distinct: HashSet<_> = (0..64).flat_map(|x| (0..36).map(move |y| (x, y))).map(|(x, y)| fb.get(x, y)).collect();
        assert!(distinct.len() > 8);
    }

    #[test]
    fn keys_step_one_hex_and_a_click_on_an_enemy_walks_up_and_hits_it() {
        let mut g = arena(30);
        let hero = g.add_unit("Hero", Team::Player, hex(0, 0), 20, 8, 1, 6, 0);
        let orc = g.add_unit("Orc", Team::Enemy, hex(7, 0), 30, 4, 1, 2, 3);
        g.move_dir(hero, 0).unwrap();
        assert_eq!(g.unit(hero).hex, hex(1, 0));
        g.move_dir(hero, 5).unwrap();
        assert_eq!(g.unit(hero).hex, hex(2, -1));
        // outside a fight, "attack" walks as close as it can
        g.attack_or_approach(hero, orc).unwrap();
        assert!(g.unit(hero).hex.distance(hex(7, 0)) <= 3, "{:?}", g.unit(hero).hex);
        // force a fight and approach from far away within movement
        g.units[orc].aggro = 6;
        g.units[orc].engaged = true;
        g.mode = Mode::Battle { phase: Team::Player, round: 1 };
        g.units[hero].hex = hex(1, 0);
        g.units[hero].mp = 8;
        let ev = g.attack_or_approach(hero, orc).unwrap();
        assert!(matches!(ev.first(), Some(Event::Moved { .. })) && ev.iter().any(|e| matches!(e, Event::Attacked { .. })));
        assert_eq!(g.unit(hero).hex.distance(g.unit(orc).hex), 1);
        assert!(g.attack_or_approach(hero, hero).is_err());
        g.units[hero].mp = 0;
        g.units[hero].acted = false;
        g.units[hero].hex = hex(-6, 0);
        assert!(g.attack_or_approach(hero, orc).is_err(), "too far for the movement left");
    }

    #[test]
    fn a_decorated_scene_can_be_redone_without_rebuilding_the_ground() {
        let mut g = arena(20);
        let hero = g.add_unit("Hero", Team::Player, hex(0, 0), 20, 6, 1, 5, 0);
        let (mut s, base) = g.base_scene(hex(0, 0), 10);
        let tris = s.meshes[0].triangle_count();
        g.decorate(&mut s, &base, &View::for_unit(&g, hero));
        let n1 = s.nodes.len();
        assert!(n1 > base.nodes);
        g.decorate(&mut s, &base, &View::default());
        assert!(s.nodes.len() < n1 && s.nodes.len() > base.nodes, "units only");
        assert_eq!(s.meshes[0].triangle_count(), tris);
        let mut v = View::default();
        v.positions.insert(hero, v3(5.0, 3.0, 5.0));
        g.decorate(&mut s, &base, &v);
        assert!(s.nodes.iter().any(|n| (n.pos.x - 5.0).abs() < 1e-3 && n.name == "Hero"));
    }
}
