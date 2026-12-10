//! Mod project: the mod files, typed with the game own (`oc_mod`) raw types.
//!
//! No mod structure is redefined here: `oc_mod` raw types (where references are names) are
//! loaded, edited and written back. This module only adds editing helpers (extension traits,
//! new item templates) and the RON writer.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use serde::{Serialize, de::DeserializeOwned};

pub use oc_mod::{
    Mod as ModRon,
    ammunition::{
        Ammunition as AmmunitionKindOf, AmmunitionRaw as Ammunition, AmmunitionType,
        Cartridge as AmmunitionCartridge, WarheadRaw,
    },
    armament::ShotModeRaw as ShotMode,
    grenade::{GrenadeNature, GrenadeRaw as Grenade},
    illustration::{RawIllustrations as Illustrations, SpriteSheet},
    magazine::{Cartridge as MagazineData, Magazine, MagazineType},
    nature::{ImpactKind, Interception, MovementForce, NatureRaw as Nature},
    shell::ShellRaw as Shell,
    squad::{Individual, Magazine as SquadMagazine, Shells as ShellsCount, SquadPreset},
    support::SupportRaw as Support,
    vehicle::{CrewRole, VehicleRaw as Vehicle},
    weapons::{GunRaw as Gun, WeaponKind, WeaponRaw as Weapon, WeaponType},
};
pub use oc_root::{
    craters::CraterType,
    material::MaterialKind,
    physics::{DegreesPerSeconds, Grams, Meters, MetersSeconds, Seconds},
};

// ---------------------------------------------------------------------------------------------
// Enumerations helpers
// ---------------------------------------------------------------------------------------------

pub const MATERIAL_KINDS: [MaterialKind; 3] = [
    MaterialKind::Individual,
    MaterialKind::Vehicle,
    MaterialKind::Projectile,
];

pub const WEAPON_TYPES: [WeaponType; 5] = [
    WeaponType::Rifle,
    WeaponType::MachineGun,
    WeaponType::RocketLauncher,
    WeaponType::SpigotMortar,
    WeaponType::RecoillessLauncher,
];

pub const CREW_ROLES: [CrewRole; 6] = [
    CrewRole::Commander,
    CrewRole::Gunner,
    CrewRole::Loader,
    CrewRole::Driver,
    CrewRole::Operator,
    CrewRole::Passenger,
];

/// Names accepted in nature `alters` (`oc_root::alter::Alter`)
pub fn alters() -> Vec<String> {
    use oc_root::alter::Alter;
    use strum::IntoEnumIterator;
    Alter::iter().map(|a| format!("{a:?}")).collect()
}

/// Sprite sheet used to display individuals holding this weapon type
pub fn weapon_sprite(type_: WeaponType) -> &'static str {
    match type_ {
        WeaponType::Rifle => "weapon_rifle.png",
        WeaponType::MachineGun => "weapon_machinegun.png",
        WeaponType::RocketLauncher => "weapon_rocket_launcher.png",
        WeaponType::SpigotMortar => "weapon_spigot_mortar.png",
        WeaponType::RecoillessLauncher => "weapon_recoilless_launcher.png",
    }
}

// ---------------------------------------------------------------------------------------------
// Extension traits (editing of oc_mod raw enums)
// ---------------------------------------------------------------------------------------------

pub trait WeaponExt {
    fn gun_mut(&mut self) -> &mut Gun;
    fn weapon_type(&self) -> WeaponType;
    fn set_weapon_type(&mut self, type_: WeaponType);
}

impl WeaponExt for Weapon {
    fn gun_mut(&mut self) -> &mut Gun {
        match self {
            WeaponKind::Rifle(g)
            | WeaponKind::MachineGun(g)
            | WeaponKind::RocketLauncher(g)
            | WeaponKind::SpigotMortar(g)
            | WeaponKind::RecoillessLauncher(g) => g,
        }
    }

    fn weapon_type(&self) -> WeaponType {
        match self {
            WeaponKind::Rifle(_) => WeaponType::Rifle,
            WeaponKind::MachineGun(_) => WeaponType::MachineGun,
            WeaponKind::RocketLauncher(_) => WeaponType::RocketLauncher,
            WeaponKind::SpigotMortar(_) => WeaponType::SpigotMortar,
            WeaponKind::RecoillessLauncher(_) => WeaponType::RecoillessLauncher,
        }
    }

    fn set_weapon_type(&mut self, type_: WeaponType) {
        let gun = self.gun().clone();
        *self = match type_ {
            WeaponType::Rifle => WeaponKind::Rifle(gun),
            WeaponType::MachineGun => WeaponKind::MachineGun(gun),
            WeaponType::RocketLauncher => WeaponKind::RocketLauncher(gun),
            WeaponType::SpigotMortar => WeaponKind::SpigotMortar(gun),
            WeaponType::RecoillessLauncher => WeaponKind::RecoillessLauncher(gun),
        };
    }
}

pub trait AmmunitionExt {
    fn ammunition_type(&self) -> AmmunitionType;
    fn set_ammunition_type(&mut self, type_: AmmunitionType);
    fn name_mut(&mut self) -> &mut String;
    fn model_mut(&mut self) -> &mut String;
    /// Shell name (warheads only)
    fn shell_name(&self) -> Option<&String>;
    fn shell_name_mut(&mut self) -> Option<&mut String>;
}

impl AmmunitionExt for Ammunition {
    fn ammunition_type(&self) -> AmmunitionType {
        match self {
            AmmunitionKindOf::Cartridge(_) => AmmunitionType::Cartridge,
            AmmunitionKindOf::Warhead(_) => AmmunitionType::Warhead,
        }
    }

    fn set_ammunition_type(&mut self, type_: AmmunitionType) {
        if self.ammunition_type() == type_ {
            return;
        }
        let name = self.name().to_string();
        let model = self.model().clone();
        *self = match type_ {
            AmmunitionType::Cartridge => {
                AmmunitionKindOf::Cartridge(AmmunitionCartridge { name, model })
            }
            AmmunitionType::Warhead => AmmunitionKindOf::Warhead(WarheadRaw {
                name,
                model,
                shell: String::new(),
            }),
        };
    }

    fn name_mut(&mut self) -> &mut String {
        match self {
            AmmunitionKindOf::Cartridge(c) => &mut c.name,
            AmmunitionKindOf::Warhead(w) => &mut w.name,
        }
    }

    fn model_mut(&mut self) -> &mut String {
        match self {
            AmmunitionKindOf::Cartridge(c) => &mut c.model,
            AmmunitionKindOf::Warhead(w) => &mut w.model,
        }
    }

    fn shell_name(&self) -> Option<&String> {
        match self {
            AmmunitionKindOf::Cartridge(_) => None,
            AmmunitionKindOf::Warhead(w) => Some(&w.shell),
        }
    }

    fn shell_name_mut(&mut self) -> Option<&mut String> {
        match self {
            AmmunitionKindOf::Cartridge(_) => None,
            AmmunitionKindOf::Warhead(w) => Some(&mut w.shell),
        }
    }
}

pub trait MagazineExt {
    fn data(&self) -> &MagazineData;
    fn data_mut(&mut self) -> &mut MagazineData;
    fn magazine_type(&self) -> MagazineType;
    fn set_magazine_type(&mut self, type_: MagazineType);
}

impl MagazineExt for Magazine {
    fn data(&self) -> &MagazineData {
        match self {
            Magazine::Cartridge(c) | Magazine::Round(c) => c,
        }
    }

    fn data_mut(&mut self) -> &mut MagazineData {
        match self {
            Magazine::Cartridge(c) | Magazine::Round(c) => c,
        }
    }

    fn magazine_type(&self) -> MagazineType {
        match self {
            Magazine::Cartridge(_) => MagazineType::Cartridge,
            Magazine::Round(_) => MagazineType::Round,
        }
    }

    fn set_magazine_type(&mut self, type_: MagazineType) {
        let data = self.data().clone();
        *self = match type_ {
            MagazineType::Cartridge => Magazine::Cartridge(data),
            MagazineType::Round => Magazine::Round(data),
        };
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShotKind {
    Single,
    Burst3,
    Burst6,
}

impl ShotKind {
    pub const ALL: [ShotKind; 3] = [ShotKind::Single, ShotKind::Burst3, ShotKind::Burst6];
}

pub trait ShotModeExt {
    fn kind(&self) -> ShotKind;
    fn set_kind(&mut self, kind: ShotKind);
    /// Burst interval (not for `Single`)
    fn interval_mut(&mut self) -> Option<&mut Seconds>;
    fn sounds_ref(&self) -> &Vec<String>;
    fn sounds_mut(&mut self) -> &mut Vec<String>;
}

impl ShotModeExt for ShotMode {
    fn kind(&self) -> ShotKind {
        match self {
            ShotMode::Single { .. } => ShotKind::Single,
            ShotMode::Burst3 { .. } => ShotKind::Burst3,
            ShotMode::Burst6 { .. } => ShotKind::Burst6,
        }
    }

    fn set_kind(&mut self, kind: ShotKind) {
        if self.kind() == kind {
            return;
        }
        let sounds = self.sounds_ref().clone();
        let interval = self.interval_mut().map(|i| *i).unwrap_or(Seconds(0.2));
        *self = new_shot_mode(kind, interval, sounds);
    }

    fn interval_mut(&mut self) -> Option<&mut Seconds> {
        match self {
            ShotMode::Single { .. } => None,
            ShotMode::Burst3 { interval, .. } | ShotMode::Burst6 { interval, .. } => {
                Some(interval)
            }
        }
    }

    fn sounds_ref(&self) -> &Vec<String> {
        match self {
            ShotMode::Single { sounds }
            | ShotMode::Burst3 { sounds, .. }
            | ShotMode::Burst6 { sounds, .. } => sounds,
        }
    }

    fn sounds_mut(&mut self) -> &mut Vec<String> {
        match self {
            ShotMode::Single { sounds }
            | ShotMode::Burst3 { sounds, .. }
            | ShotMode::Burst6 { sounds, .. } => sounds,
        }
    }
}

pub fn new_shot_mode(kind: ShotKind, interval: Seconds, sounds: Vec<String>) -> ShotMode {
    match kind {
        ShotKind::Single => ShotMode::Single { sounds },
        ShotKind::Burst3 => ShotMode::Burst3 { interval, sounds },
        ShotKind::Burst6 => ShotMode::Burst6 { interval, sounds },
    }
}

pub trait SpriteSheetExt {
    /// Pixel rectangle (x, y, w, h) of sprite at `index` (same formula than `oc_mod`)
    fn rect(&self, index: usize) -> (u32, u32, u32, u32);
    fn position(&self, name: &str) -> Option<usize>;
}

impl SpriteSheetExt for SpriteSheet {
    fn rect(&self, index: usize) -> (u32, u32, u32, u32) {
        let i = index as u32;
        let columns = self.columns.max(1);
        (
            self.start_x + (i % columns) * self.sprite_width,
            self.start_y + (i / columns) * self.sprite_height,
            self.sprite_width,
            self.sprite_height,
        )
    }

    fn position(&self, name: &str) -> Option<usize> {
        self.sprites.iter().position(|s| s == name)
    }
}

// ---------------------------------------------------------------------------------------------
// New items templates (parsed with the game types)
// ---------------------------------------------------------------------------------------------

fn template<T: DeserializeOwned>(text: &str) -> T {
    ron::Options::default()
        .from_str(text)
        .unwrap_or_else(|e| panic!("Invalid template ({e}): {text}"))
}

pub fn new_nature(name: &str) -> Nature {
    let mut n: Nature =
        template("(name: \"\", opacity: 0.0, z: Meters(0.0), deny: [], crater: Some(Mud))");
    n.name = name.to_string();
    n
}

pub fn new_ammunition(name: &str) -> Ammunition {
    AmmunitionKindOf::Cartridge(AmmunitionCartridge {
        name: name.to_string(),
        model: String::new(),
    })
}

pub fn new_magazine(name: &str) -> Magazine {
    Magazine::Cartridge(MagazineData {
        name: name.to_string(),
        capacity: 10,
        accept: vec![],
        weight: Grams(300),
    })
}

pub fn new_shell(name: &str) -> Shell {
    let mut s: Shell = template(
        "(name: \"\", velocity: MetersSeconds(500.0), kill_rayon: Meters(2.0), \
         stunned_rayon: Meters(5.0), shrapnel_rayon: Meters(10.0), suppress_rayon: Meters(15.0), \
         destruction_rayon: Meters(2.0), destruction_force: 0.3, shrapnel_quantity: 10, \
         penetration_force: 0.3)",
    );
    s.name = name.to_string();
    s
}

pub fn new_weapon(name: &str) -> Weapon {
    WeaponKind::Rifle(Gun {
        name: name.to_string(),
        amunitions: vec![],
        magazines: vec![],
        shots: vec![ShotMode::Single { sounds: vec![] }],
        interval: Seconds(1.0),
        velocity: MetersSeconds(300.0),
        reload: Seconds(2.0),
        reload_sound: None,
        aim: Seconds(3.0),
        inaccuracy: 0.2,
        range: None,
        weight: Grams(4000),
    })
}

pub fn new_grenade(name: &str) -> Grenade {
    let mut g: Grenade = template(
        "(name: \"\", blast_rayon: Meters(5.0), shrapnel_rayon: Meters(15.0), \
         suppress_rayon: Meters(20.0), shrapnel_quantity: 15, nature: Frag)",
    );
    g.name = name.to_string();
    g
}

pub fn new_support(name: &str) -> Support {
    Support {
        name: name.to_string(),
        shell: String::new(),
        series: 2,
        shells_by_serie: 5,
        radius: Meters(30.0),
        prepare: Seconds(1.0),
        serie_interval: Seconds(5.0),
        shell_interval: Seconds(0.5),
        between_wait: Seconds(60.0),
    }
}

pub fn new_vehicle(name: &str, row: u8) -> Vehicle {
    Vehicle {
        name: name.to_string(),
        row,
        crew: vec![CrewRole::Commander, CrewRole::Gunner, CrewRole::Driver],
        size: (Meters(2.6), Meters(5.8)),
        height: Meters(2.7),
        speed: MetersSeconds(3.0),
        chassis_rotation_speed: DegreesPerSeconds(15.0),
        turret_rotation_speed: DegreesPerSeconds(20.0),
        reload_duration: Seconds(10.0),
        aim_duration: Seconds(3.0),
        inaccuracy: 0.2,
        penetration_resistance: 0.5,
        compatible_shell: vec![],
        fire_sounds: vec![],
    }
}

pub fn new_individual() -> Individual {
    template("(illustration: \"default\", weapons: (main: None), magazines: [])")
}

pub fn new_squad(label: &str) -> SquadPreset {
    SquadPreset {
        label: label.to_string(),
        illustration: "default".into(),
        individuals: vec![new_individual()],
        vehicle: None,
        shells: vec![],
    }
}

pub fn new_mod_ron() -> ModRon {
    template(
        "(name: \"my_mod\", version: 1, a_name: \"Allied\", b_name: \"Axis\", \
         a_color: (60, 120, 255), b_color: (255, 70, 70))",
    )
}

pub fn new_illustrations() -> Illustrations {
    template(
        "(ingame_squads: (start_x: 0, start_y: 300, columns: 10, sprite_width: 50, \
         sprite_height: 50, sprites: [\"default\"]), ingame_individuals: (start_x: 0, \
         start_y: 0, columns: 10, sprite_width: 30, sprite_height: 30, sprites: [\"default\"]))",
    )
}

// ---------------------------------------------------------------------------------------------
// Files
// ---------------------------------------------------------------------------------------------

pub const ILLUSTRATIONS_PNG: &str = "illustrations.png";
pub const VEHICLES_PNG: &str = "vehicles.png";
/// `vehicles.png` columns: chassis, chassis shadow, turret, turret shadow
pub const VEHICLE_COLUMNS: u32 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FileKind {
    Mod,
    Natures,
    Ammunitions,
    Magazines,
    Shells,
    Weapons,
    Grenades,
    Supports,
    Vehicles,
    Squads,
    Illustrations,
}

impl FileKind {
    pub const ALL: [FileKind; 11] = [
        FileKind::Mod,
        FileKind::Natures,
        FileKind::Ammunitions,
        FileKind::Magazines,
        FileKind::Shells,
        FileKind::Weapons,
        FileKind::Grenades,
        FileKind::Supports,
        FileKind::Vehicles,
        FileKind::Squads,
        FileKind::Illustrations,
    ];

    pub fn file_name(self) -> &'static str {
        match self {
            FileKind::Mod => oc_mod::MOD_RON,
            FileKind::Natures => oc_mod::nature::NATURES_RON,
            FileKind::Ammunitions => oc_mod::ammunition::PROJECTILES_RON,
            FileKind::Magazines => oc_mod::magazine::MAGAZINES_RON,
            FileKind::Shells => oc_mod::shell::SHELLS_RON,
            FileKind::Weapons => oc_mod::weapons::WEAPONS_RON,
            FileKind::Grenades => oc_mod::grenade::GRENADES_RON,
            FileKind::Supports => oc_mod::support::SUPPORT_RON,
            FileKind::Vehicles => oc_mod::vehicle::VEHICLES_RON,
            FileKind::Squads => oc_mod::squad::SQUADS_RON,
            FileKind::Illustrations => oc_mod::illustration::ILLUSTRATION_RON,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// RON writer
// ---------------------------------------------------------------------------------------------

/// Struct names written by RON `struct_names` which are not wanted (mod files write `(...)`)
const STRUCT_NAMES: [&str; 18] = [
    "Mod",
    "NatureRaw",
    "Movement",
    "IndividualMovement",
    "Intercept",
    "Gun",
    "Shell",
    "Grenade",
    "Support",
    "Vehicle",
    "SquadPreset",
    "Individual",
    "Weapons",
    "Magazine",
    "Shells",
    "RawIllustrations",
    "SpriteSheet",
    "SoundGroupsNames",
];
/// Names used both as struct and enum variant (`Cartridge(Cartridge(...))`): the struct one is
/// the one directly following a `(`
const AMBIGUOUS_NAMES: [&str; 2] = ["Cartridge", "Warhead"];

/// Remove struct names from RON written with `struct_names(true)`, keeping enum variants and
/// newtypes units (`Meters(1.5)`), like hand written mod files.
fn strip_struct_names(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let mut last_significant: Option<char> = None;
    while i < chars.len() {
        let c = chars[i];
        if c == '"' {
            // String literal
            out.push(c);
            i += 1;
            while i < chars.len() {
                out.push(chars[i]);
                if chars[i] == '\\' && i + 1 < chars.len() {
                    out.push(chars[i + 1]);
                    i += 2;
                    continue;
                }
                i += 1;
                if chars[i - 1] == '"' {
                    break;
                }
            }
            last_significant = Some('"');
            continue;
        }
        if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let ident: String = chars[start..i].iter().collect();
            let followed_by_paren = chars.get(i) == Some(&'(');
            let strip = followed_by_paren
                && (STRUCT_NAMES.contains(&ident.as_str())
                    || (AMBIGUOUS_NAMES.contains(&ident.as_str())
                        && last_significant == Some('(')));
            if !strip {
                out.push_str(&ident);
            }
            last_significant = Some('a');
            continue;
        }
        if !c.is_whitespace() {
            last_significant = Some(c);
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Put short lists and tuples of scalars on one line (`["a", "b"]`, `(60, 120, 255)`)
fn compact_short_groups(text: &str) -> String {
    const MAX: usize = 90;
    let lines: Vec<&str> = text.lines().collect();
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim_end();
        if trimmed.ends_with('[') || trimmed.ends_with('(') {
            let open = trimmed.chars().last().unwrap_or('[');
            let close = if open == '[' { ']' } else { ')' };
            // Collect scalar items until the closing line
            let mut items = vec![];
            let mut j = i + 1;
            let mut ok = false;
            while j < lines.len() {
                let item = lines[j].trim();
                if item.starts_with(close) {
                    ok = true;
                    break;
                }
                let scalar = item.trim_end_matches(',');
                if scalar.contains(['(', ')', '[', ']', ':']) && !scalar.starts_with('"') {
                    break;
                }
                if scalar.starts_with('"') && scalar[1..].contains('"') && !scalar.ends_with('"') {
                    break;
                }
                items.push(scalar.to_string());
                j += 1;
            }
            if ok && !items.is_empty() {
                let closing = lines[j].trim();
                let joined = format!("{trimmed}{}{closing}", items.join(", "));
                if joined.trim_start().len() <= MAX {
                    out.push(joined);
                    i = j + 1;
                    continue;
                }
            }
        }
        out.push(line.to_string());
        i += 1;
    }
    out.join("\n")
}

pub fn to_ron<T: Serialize>(value: &T) -> Result<String, ron::Error> {
    let config = ron::ser::PrettyConfig::new()
        .indentor("    ".to_string())
        .struct_names(true);
    let text = ron::ser::to_string_pretty(value, config)?;
    let mut text = compact_short_groups(&strip_struct_names(&text));
    text.push('\n');
    Ok(text)
}

fn parse<T: DeserializeOwned>(text: &str) -> Result<T, String> {
    ron::Options::default()
        .from_str::<T>(text)
        .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------------------------
// Whole mod
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct BrokenFile {
    pub text: String,
    pub error: String,
}

#[derive(Debug, Clone)]
pub struct ModProject {
    pub dir: Option<PathBuf>,
    pub mod_ron: ModRon,
    pub natures: Vec<Nature>,
    pub ammunitions: Vec<Ammunition>,
    pub magazines: Vec<Magazine>,
    pub shells: Vec<Shell>,
    pub weapons: Vec<Weapon>,
    pub grenades: Vec<Grenade>,
    pub supports: Vec<Support>,
    pub vehicles: Vec<Vehicle>,
    pub squads: Vec<SquadPreset>,
    pub illustrations: Illustrations,
    /// Files of `sounds/` folder
    pub sounds: Vec<String>,
    /// Files of `sprites/` folder
    pub sprites: Vec<String>,
    /// Files which failed to parse: their raw text is kept and they are not overwritten on save
    /// (unless fixed through the raw editor)
    pub broken: BTreeMap<FileKind, BrokenFile>,
}

impl Default for ModProject {
    fn default() -> Self {
        Self {
            dir: None,
            mod_ron: new_mod_ron(),
            natures: vec![],
            ammunitions: vec![],
            magazines: vec![],
            shells: vec![],
            weapons: vec![],
            grenades: vec![],
            supports: vec![],
            vehicles: vec![],
            squads: vec![],
            illustrations: new_illustrations(),
            sounds: vec![],
            sprites: vec![],
            broken: BTreeMap::new(),
        }
    }
}

fn list_dir(dir: &Path) -> Vec<String> {
    let mut files: Vec<String> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(|e| e.ok())
                .filter(|e| e.path().is_file())
                .filter_map(|e| e.file_name().to_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    files
}

impl ModProject {
    /// Minimal starting point for a new mod
    pub fn new_empty() -> Self {
        let mut generic = new_nature("ShortGrass");
        generic.alters = alters();
        Self {
            natures: vec![generic],
            ..Default::default()
        }
    }

    pub fn sounds_dir(&self) -> Option<PathBuf> {
        self.dir
            .as_ref()
            .map(|d| d.join(oc_mod::sound::SOUNDS_FOLDER))
    }

    pub fn sprites_dir(&self) -> Option<PathBuf> {
        self.dir.as_ref().map(|d| d.join("sprites"))
    }

    pub fn load(dir: &Path) -> anyhow::Result<Self> {
        anyhow::ensure!(dir.is_dir(), "{} is not a directory", dir.display());
        let mut project = ModProject {
            dir: Some(dir.to_path_buf()),
            ..Default::default()
        };

        for kind in FileKind::ALL {
            let path = dir.join(kind.file_name());
            let Ok(text) = std::fs::read_to_string(&path) else {
                // Missing files stay empty (squads.ron is optional in the game)
                continue;
            };
            if let Err(error) = project.parse_file(kind, &text) {
                project.broken.insert(kind, BrokenFile { text, error });
            }
        }

        project.refresh_assets();
        Ok(project)
    }

    pub fn refresh_assets(&mut self) {
        if let Some(dir) = self.sounds_dir() {
            self.sounds = list_dir(&dir);
        }
        if let Some(dir) = self.sprites_dir() {
            self.sprites = list_dir(&dir)
                .into_iter()
                .filter(|f| {
                    let f = f.to_lowercase();
                    f.ends_with(".png") || f.ends_with(".jpg") || f.ends_with(".bmp")
                })
                .collect();
        }
    }

    /// Parse given file content into project
    pub fn parse_file(&mut self, kind: FileKind, text: &str) -> Result<(), String> {
        match kind {
            FileKind::Mod => self.mod_ron = parse(text)?,
            FileKind::Natures => self.natures = parse(text)?,
            FileKind::Ammunitions => self.ammunitions = parse(text)?,
            FileKind::Magazines => self.magazines = parse(text)?,
            FileKind::Shells => self.shells = parse(text)?,
            FileKind::Weapons => self.weapons = parse(text)?,
            FileKind::Grenades => self.grenades = parse(text)?,
            FileKind::Supports => self.supports = parse(text)?,
            FileKind::Vehicles => self.vehicles = parse(text)?,
            FileKind::Squads => self.squads = parse(text)?,
            FileKind::Illustrations => self.illustrations = parse(text)?,
        }
        Ok(())
    }

    /// RON text of given file, as it would be saved
    pub fn file_text(&self, kind: FileKind) -> Result<String, ron::Error> {
        match kind {
            FileKind::Mod => to_ron(&self.mod_ron),
            FileKind::Natures => to_ron(&self.natures),
            FileKind::Ammunitions => to_ron(&self.ammunitions),
            FileKind::Magazines => to_ron(&self.magazines),
            FileKind::Shells => to_ron(&self.shells),
            FileKind::Weapons => to_ron(&self.weapons),
            FileKind::Grenades => to_ron(&self.grenades),
            FileKind::Supports => to_ron(&self.supports),
            FileKind::Vehicles => to_ron(&self.vehicles),
            FileKind::Squads => to_ron(&self.squads),
            FileKind::Illustrations => to_ron(&self.illustrations),
        }
    }

    /// Write all files into `dir`. When `dir` differs from the current mod directory, `sounds`,
    /// `sprites` and other non RON files are copied too. Returns written files.
    pub fn save(&mut self, dir: &Path) -> anyhow::Result<Vec<PathBuf>> {
        std::fs::create_dir_all(dir)?;
        let mut written = vec![];

        if let Some(source) = self.dir.clone()
            && source.canonicalize().ok() != dir.canonicalize().ok()
        {
            copy_assets(&source, dir)?;
        }

        for kind in FileKind::ALL {
            let path = dir.join(kind.file_name());
            if let Some(broken) = self.broken.get(&kind) {
                // Keep user content untouched
                std::fs::write(&path, &broken.text)?;
                continue;
            }
            let text = self.file_text(kind)?;
            std::fs::write(&path, text)?;
            written.push(path);
        }
        std::fs::create_dir_all(dir.join(oc_mod::sound::SOUNDS_FOLDER))?;
        std::fs::create_dir_all(dir.join("sprites"))?;

        self.dir = Some(dir.to_path_buf());
        self.refresh_assets();
        Ok(written)
    }
}

/// Copy every non RON entry of `source` (sounds, sprites, credits, …) into `target`
fn copy_assets(source: &Path, target: &Path) -> anyhow::Result<()> {
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name();
        if path.is_dir() {
            copy_dir(&path, &target.join(&name))?;
        } else if path.extension().is_none_or(|e| e != "ron") {
            std::fs::copy(&path, target.join(&name))?;
        }
    }
    Ok(())
}

fn copy_dir(source: &Path, target: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(target)?;
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            copy_dir(&path, &target.join(entry.file_name()))?;
        } else {
            std::fs::copy(&path, target.join(entry.file_name()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
pub fn mod_dir(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../third_party/OpenCombat/mods")
        .join(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_mods_without_error() {
        for name in ["std1", "tests1"] {
            let project = ModProject::load(&mod_dir(name)).unwrap();
            assert!(project.broken.is_empty(), "{name}: {:?}", project.broken);
            assert!(!project.weapons.is_empty());
            assert!(!project.sounds.is_empty());
        }
    }

    /// Written files are parsed back to equal values
    #[test]
    fn roundtrip_mods() {
        for name in ["std1", "tests1"] {
            let project = ModProject::load(&mod_dir(name)).unwrap();
            let mut other = ModProject::default();
            for kind in FileKind::ALL {
                let text = project.file_text(kind).unwrap();
                other
                    .parse_file(kind, &text)
                    .unwrap_or_else(|e| panic!("{name} {kind:?}: {e}\n{text}"));
            }
            assert_eq!(project.mod_ron, other.mod_ron);
            assert_eq!(project.natures, other.natures);
            assert_eq!(project.ammunitions, other.ammunitions);
            assert_eq!(project.magazines, other.magazines);
            assert_eq!(project.shells, other.shells);
            assert_eq!(project.weapons, other.weapons);
            assert_eq!(project.grenades, other.grenades);
            assert_eq!(project.supports, other.supports);
            assert_eq!(project.vehicles, other.vehicles);
            assert_eq!(project.squads, other.squads);
            assert_eq!(project.illustrations, other.illustrations);
        }
    }

    #[test]
    fn written_style() {
        let project = ModProject::load(&mod_dir("std1")).unwrap();
        let weapons = project.file_text(FileKind::Weapons).unwrap();
        assert!(weapons.contains("Rifle((\n"), "{weapons}");
        assert!(weapons.contains("Seconds(1.0)"));
        assert!(!weapons.contains("(Gun("));
        let ammunitions = project.file_text(FileKind::Ammunitions).unwrap();
        assert!(ammunitions.contains("Cartridge((\n"), "{ammunitions}");
        assert!(ammunitions.contains("Warhead((\n"));
        let natures = project.file_text(FileKind::Natures).unwrap();
        assert!(natures.contains("Meters(2.5)"));
        assert!(!natures.contains("NatureRaw"));
    }

    #[test]
    fn new_items_are_valid() {
        new_nature("a");
        new_shell("a");
        new_grenade("a");
        new_individual();
        new_squad("a");
        new_mod_ron();
        new_illustrations();
        assert!(alters().contains(&"Generic".to_string()));
    }

    #[test]
    fn saved_std1_loads_in_game() {
        let mut project = ModProject::load(&mod_dir("std1")).unwrap();
        let dir = std::env::temp_dir().join("oc_mod_builder_test_std1");
        let _ = std::fs::remove_dir_all(&dir);
        project.save(&dir).unwrap();
        oc_mod::Mod::load(&dir, None).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
