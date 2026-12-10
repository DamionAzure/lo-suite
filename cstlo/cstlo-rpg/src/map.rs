//! The two areas: Lantern Quay (the town) and the Harbour Road (monsters, then the cove).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapId {
    Town,
    Road,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ground {
    Cobble,
    Sand,
    Grass,
    Water,
    Plank,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Shop,
    Inn,
    Hall,
    House,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoorKind {
    Shop,
    Inn,
    Locked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropKind {
    Fountain,
    Booth,
    Tree,
    Barrel,
    Crate,
    Lamp,
    Flowers,
    Boat,
    Rock,
}

impl PropKind {
    /// Footprint in tiles.
    pub fn size(self) -> (i32, i32) {
        match self {
            PropKind::Fountain => (2, 2),
            PropKind::Booth => (5, 3),
            PropKind::Boat => (4, 2),
            _ => (1, 1),
        }
    }
    pub fn solid(self) -> bool {
        self != PropKind::Flowers
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Building {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub style: Style,
}

#[derive(Clone, Copy, Debug)]
pub struct Prop {
    pub x: i32,
    pub y: i32,
    pub kind: PropKind,
}

#[derive(Clone, Copy, Debug)]
pub struct Door {
    pub x: i32,
    pub y: i32,
    pub kind: DoorKind,
}

/// Walking into this rectangle of tiles moves you to another map.
#[derive(Clone, Copy, Debug)]
pub struct Exit {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub to: MapId,
    pub at: (i32, i32),
}

pub struct Map {
    pub id: MapId,
    pub name: &'static str,
    pub w: i32,
    pub h: i32,
    pub ground: Vec<Ground>,
    pub solid: Vec<bool>,
    pub buildings: Vec<Building>,
    pub props: Vec<Prop>,
    pub doors: Vec<Door>,
    pub exits: Vec<Exit>,
    /// Monsters roam the grass here.
    pub wild: bool,
}

impl Map {
    fn new(id: MapId, name: &'static str, w: i32, h: i32, g: Ground) -> Map {
        Map {
            id,
            name,
            w,
            h,
            ground: vec![g; (w * h) as usize],
            solid: vec![false; (w * h) as usize],
            buildings: vec![],
            props: vec![],
            doors: vec![],
            exits: vec![],
            wild: false,
        }
    }

    pub fn inside(&self, x: i32, y: i32) -> bool {
        x >= 0 && y >= 0 && x < self.w && y < self.h
    }

    pub fn ground_at(&self, x: i32, y: i32) -> Ground {
        if self.inside(x, y) {
            self.ground[(y * self.w + x) as usize]
        } else {
            Ground::Water
        }
    }

    pub fn blocked(&self, x: i32, y: i32) -> bool {
        !self.inside(x, y) || self.solid[(y * self.w + x) as usize] || self.ground_at(x, y) == Ground::Water
    }

    fn fill(&mut self, x: i32, y: i32, w: i32, h: i32, g: Ground) {
        for j in y..y + h {
            for i in x..x + w {
                if self.inside(i, j) {
                    self.ground[(j * self.w + i) as usize] = g;
                }
            }
        }
    }

    fn block(&mut self, x: i32, y: i32, w: i32, h: i32) {
        for j in y..y + h {
            for i in x..x + w {
                if self.inside(i, j) {
                    self.solid[(j * self.w + i) as usize] = true;
                }
            }
        }
    }

    fn building(&mut self, x: i32, y: i32, w: i32, h: i32, style: Style, door: Option<(i32, DoorKind)>) {
        self.buildings.push(Building { x, y, w, h, style });
        self.block(x, y, w, h);
        if let Some((dx, kind)) = door {
            self.doors.push(Door { x: x + dx, y: y + h - 1, kind });
        }
    }

    fn prop(&mut self, x: i32, y: i32, kind: PropKind) {
        self.props.push(Prop { x, y, kind });
        if kind.solid() {
            let (w, h) = kind.size();
            self.block(x, y, w, h);
        }
    }

    pub fn door_at(&self, x: i32, y: i32) -> Option<Door> {
        self.doors.iter().copied().find(|d| d.x == x && d.y == y)
    }

    pub fn exit_at(&self, x: i32, y: i32) -> Option<Exit> {
        self.exits.iter().copied().find(|e| x >= e.x && x < e.x + e.w && y >= e.y && y < e.y + e.h)
    }

    pub fn get(id: MapId) -> Map {
        match id {
            MapId::Town => town(),
            MapId::Road => road(),
        }
    }
}

fn town() -> Map {
    let mut m = Map::new(MapId::Town, "Lantern Quay", 40, 30, Ground::Cobble);
    // harbour along the top, with a pier
    m.fill(0, 0, 40, 3, Ground::Water);
    m.fill(14, 2, 12, 1, Ground::Plank);
    m.fill(19, 3, 2, 1, Ground::Plank);
    // sandy edges and a grassy strip along the bottom
    m.fill(0, 26, 40, 4, Ground::Grass);
    m.fill(17, 26, 6, 4, Ground::Sand);
    for (x, y, w, h, s, d) in [
        (3, 5, 8, 5, Style::Shop, Some((3, DoorKind::Shop))),
        (29, 5, 8, 5, Style::Inn, Some((3, DoorKind::Inn))),
        (14, 4, 12, 6, Style::Hall, Some((5, DoorKind::Locked))),
        (3, 19, 7, 5, Style::House, Some((3, DoorKind::Locked))),
        (30, 19, 7, 5, Style::House, Some((3, DoorKind::Locked))),
    ] {
        m.building(x, y, w, h, s, d);
    }
    m.prop(17, 14, PropKind::Booth);
    m.prop(19, 20, PropKind::Fountain);
    for (x, y) in [(12, 11), (27, 11), (12, 17), (27, 17), (15, 23), (24, 23)] {
        m.prop(x, y, PropKind::Lamp);
    }
    for (x, y) in [(11, 20), (2, 11), (37, 11), (12, 8), (28, 25)] {
        m.prop(x, y, PropKind::Barrel);
    }
    for (x, y) in [(11, 21), (36, 17), (1, 8)] {
        m.prop(x, y, PropKind::Crate);
    }
    for (x, y) in [(1, 25), (38, 25), (6, 25), (33, 25), (13, 25), (26, 25)] {
        m.prop(x, y, PropKind::Tree);
    }
    for (x, y) in [(6, 11), (7, 11), (32, 11), (33, 11), (22, 17), (16, 20)] {
        m.prop(x, y, PropKind::Flowers);
    }
    m.prop(4, 1, PropKind::Boat);
    m.prop(33, 1, PropKind::Boat);
    // south gate to the road
    m.exits.push(Exit { x: 18, y: 29, w: 4, h: 1, to: MapId::Road, at: (19, 2) });
    m
}

fn road() -> Map {
    let mut m = Map::new(MapId::Road, "Harbour Road", 36, 46, Ground::Grass);
    m.wild = true;
    // a winding sandy track from the gate in the north down to the cove
    let path: [(i32, i32); 9] = [(18, 0), (18, 6), (12, 9), (10, 15), (16, 20), (24, 24), (24, 30), (16, 35), (17, 41)];
    for w in path.windows(2) {
        let ((x0, y0), (x1, y1)) = (w[0], w[1]);
        let n = (x1 - x0).abs().max((y1 - y0).abs()).max(1);
        for i in 0..=n {
            let (x, y) = (x0 + (x1 - x0) * i / n, y0 + (y1 - y0) * i / n);
            m.fill(x - 1, y, 3, 1, Ground::Sand);
            m.fill(x - 1, y + 1, 3, 1, Ground::Sand);
        }
    }
    // the sea on the right and a cove at the bottom
    m.fill(30, 0, 6, 46, Ground::Water);
    m.fill(0, 43, 36, 3, Ground::Water);
    m.fill(10, 42, 14, 1, Ground::Sand);
    m.fill(13, 43, 8, 3, Ground::Water);
    // trees and rocks along the edges and here and there
    for y in (0..43).step_by(2) {
        m.prop(0, y, PropKind::Tree);
        m.prop(1 + (y / 2 % 3), y + 1, PropKind::Tree);
    }
    for (x, y) in [(6, 5), (22, 8), (4, 18), (26, 15), (8, 26), (20, 28), (28, 33), (6, 36), (22, 38), (27, 21)] {
        m.prop(x, y, PropKind::Rock);
    }
    for (x, y) in [(15, 12), (21, 14), (13, 24), (20, 31), (12, 33)] {
        m.prop(x, y, PropKind::Flowers);
    }
    m.exits.push(Exit { x: 17, y: 0, w: 4, h: 1, to: MapId::Town, at: (19, 27) });
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Flood fill from `from` over unblocked tiles.
    fn reach(m: &Map, from: (i32, i32)) -> Vec<bool> {
        let mut seen = vec![false; (m.w * m.h) as usize];
        let mut q = vec![from];
        while let Some((x, y)) = q.pop() {
            if m.blocked(x, y) || seen[(y * m.w + x) as usize] {
                continue;
            }
            seen[(y * m.w + x) as usize] = true;
            q.extend([(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]);
        }
        seen
    }

    #[test]
    fn the_gate_and_the_cove_are_reachable_from_the_arrival_points() {
        let town = Map::get(MapId::Town);
        let road = Map::get(MapId::Road);
        let r = reach(&town, (19, 27));
        for e in &town.exits {
            assert!(r[(e.y * town.w + e.x) as usize], "town exit unreachable");
        }
        // plaza, shop door front, inn door front
        for (x, y) in [(20, 18), (6, 10), (32, 10)] {
            assert!(r[(y * town.w + x) as usize], "{x},{y} unreachable");
        }
        let rr = reach(&road, (19, 2));
        assert!(rr[(41 * road.w + 17) as usize], "the cove is unreachable");
        assert!(rr[(0 * road.w + 18) as usize], "the way back to town is unreachable");
        for e in &road.exits {
            assert!(!road.blocked(e.x, e.y));
        }
    }

    #[test]
    fn doors_sit_in_front_of_walkable_ground() {
        let town = Map::get(MapId::Town);
        for d in &town.doors {
            assert!(town.blocked(d.x, d.y), "a door tile is solid and used by pressing at it");
            assert!(!town.blocked(d.x, d.y + 1), "nothing in front of the door at {},{}", d.x, d.y);
        }
    }
}
