//! Cross references checks (what `oc_mod::Mod::load` resolves) and relations index.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::model::{AmmunitionExt, AmmunitionType, MagazineExt, ModProject, ShotModeExt, WeaponExt, alters};

/// Category of mod item, used for navigation
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Category {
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
    Sounds,
    Sprites,
}

impl Category {
    pub fn label(self) -> &'static str {
        match self {
            Category::Mod => "Mod",
            Category::Natures => "Natures",
            Category::Ammunitions => "Ammunitions",
            Category::Magazines => "Magazines",
            Category::Shells => "Shells",
            Category::Weapons => "Weapons",
            Category::Grenades => "Grenades",
            Category::Supports => "Supports",
            Category::Vehicles => "Vehicles",
            Category::Squads => "Squads",
            Category::Illustrations => "Illustrations",
            Category::Sounds => "Sounds",
            Category::Sprites => "Sprites",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Category::Mod => "⚙",
            Category::Natures => "🌲",
            Category::Ammunitions => "•",
            Category::Magazines => "☰",
            Category::Shells => "💥",
            Category::Weapons => "🔫",
            Category::Grenades => "💣",
            Category::Supports => "📡",
            Category::Vehicles => "🚜",
            Category::Squads => "👥",
            Category::Illustrations => "🖼",
            Category::Sounds => "🔊",
            Category::Sprites => "🎨",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warning,
    Info,
}

#[derive(Debug, Clone)]
pub struct Issue {
    pub severity: Severity,
    pub category: Category,
    pub index: Option<usize>,
    pub message: String,
}

struct Checker<'a> {
    issues: Vec<Issue>,
    sounds: BTreeSet<&'a str>,
}

impl<'a> Checker<'a> {
    fn push(&mut self, severity: Severity, category: Category, index: Option<usize>, msg: String) {
        self.issues.push(Issue {
            severity,
            category,
            index,
            message: msg,
        });
    }

    fn sounds(&mut self, category: Category, index: Option<usize>, owner: &str, sounds: &[String]) {
        for sound in sounds {
            if !self.sounds.contains(sound.as_str()) {
                self.push(
                    Severity::Error,
                    category,
                    index,
                    format!("{owner}: unknown sound '{sound}' (not in sounds/)"),
                );
            }
        }
    }

    fn duplicates<'b>(&mut self, category: Category, names: impl Iterator<Item = &'b str>) {
        let mut seen = BTreeSet::new();
        for (i, name) in names.enumerate() {
            if name.trim().is_empty() {
                self.push(Severity::Error, category, Some(i), "Empty name".into());
            } else if !seen.insert(name) {
                self.push(
                    Severity::Error,
                    category,
                    Some(i),
                    format!("Duplicate name '{name}'"),
                );
            }
        }
    }
}

pub fn validate(p: &ModProject) -> Vec<Issue> {
    let mut c = Checker {
        issues: vec![],
        sounds: p.sounds.iter().map(String::as_str).collect(),
    };

    for (kind, broken) in &p.broken {
        c.push(
            Severity::Error,
            Category::Mod,
            None,
            format!("{} can't be parsed: {}", kind.file_name(), broken.error),
        );
    }
    if p.dir.is_none() {
        c.push(
            Severity::Info,
            Category::Mod,
            None,
            "Mod not saved yet: sounds and sprites folders are unknown".into(),
        );
    }

    // mod.ron
    let m = &p.mod_ron;
    if m.name.trim().is_empty() {
        c.push(Severity::Error, Category::Mod, None, "Mod name is empty".into());
    }
    let g = &m.sound_groups_names;
    for (label, list) in [
        ("die", &g.die),
        ("bullet_impact_ground", &g.bullet_impact_ground),
        ("bullet_wall_impact", &g.bullet_wall_impact),
        ("bullet_metal_impact", &g.bullet_metal_impact),
        ("unpin_grenade", &g.unpin_grenade),
        ("ambient", &g.ambient),
    ] {
        c.sounds(Category::Mod, None, &format!("sound group {label}"), list);
        if list.is_empty() {
            c.push(
                Severity::Warning,
                Category::Mod,
                None,
                format!("Sound group '{label}' is empty"),
            );
        }
    }
    for (label, one) in [
        ("main_click", &g.main_click),
        ("secondary_click", &g.secondary_click),
        ("deployment_start", &g.deployment_start),
        ("fight_start", &g.fight_start),
    ] {
        if let Some(sound) = one {
            c.sounds(
                Category::Mod,
                None,
                &format!("sound group {label}"),
                std::slice::from_ref(sound),
            );
        }
    }

    // Natures
    if p.natures.is_empty() {
        c.push(Severity::Error, Category::Natures, None, "No nature defined".into());
    }
    c.duplicates(Category::Natures, p.natures.iter().map(|n| n.name.as_str()));
    let nature_names: BTreeSet<&str> = p.natures.iter().map(|n| n.name.as_str()).collect();
    let alters = alters();
    let mut covered_alters = BTreeSet::new();
    for (i, n) in p.natures.iter().enumerate() {
        if let Some(alter) = &n.destruction_alter
            && !nature_names.contains(alter.as_str())
        {
            c.push(
                Severity::Error,
                Category::Natures,
                Some(i),
                format!("{}: destruction_alter refers to unknown nature '{alter}'", n.name),
            );
        }
        for alter in &n.alters {
            if !alters.contains(alter) {
                c.push(
                    Severity::Error,
                    Category::Natures,
                    Some(i),
                    format!("{}: unknown alter '{alter}' (expected one of {alters:?})", n.name),
                );
            }
            covered_alters.insert(alter.as_str());
        }
        for (label, v) in [
            ("opacity", n.opacity),
            ("hiding_save", n.hiding_save),
            ("destruction_resistance", n.destruction_resistance),
        ] {
            if !(0.0..=1.0).contains(&v) {
                c.push(
                    Severity::Warning,
                    Category::Natures,
                    Some(i),
                    format!("{}: {label} = {v} is outside 0..1", n.name),
                );
            }
        }
    }
    for alter in &alters {
        if !covered_alters.contains(alter.as_str()) {
            c.push(
                Severity::Error,
                Category::Natures,
                None,
                format!("No nature declares alter '{alter}' (required by the game)"),
            );
        }
    }

    // Shells
    c.duplicates(Category::Shells, p.shells.iter().map(|s| s.name.as_str()));
    let shell_names: BTreeSet<&str> = p.shells.iter().map(|s| s.name.as_str()).collect();
    for (i, s) in p.shells.iter().enumerate() {
        c.sounds(Category::Shells, Some(i), &s.name, &s.sounds);
    }

    // Ammunitions
    if p.ammunitions.is_empty() {
        c.push(Severity::Error, Category::Ammunitions, None, "No ammunition defined".into());
    }
    c.duplicates(Category::Ammunitions, p.ammunitions.iter().map(|a| a.name()));
    for (i, a) in p.ammunitions.iter().enumerate() {
        if a.model().trim().is_empty() {
            c.push(
                Severity::Error,
                Category::Ammunitions,
                Some(i),
                format!("{}: empty model", a.name()),
            );
        }
        if let Some(shell) = a.shell_name()
            && !shell_names.contains(shell.as_str())
        {
            c.push(
                Severity::Error,
                Category::Ammunitions,
                Some(i),
                format!("{}: unknown shell '{}'", a.name(), shell),
            );
        }
    }
    let models: BTreeSet<&str> = p.ammunitions.iter().map(|a| a.model().as_str()).collect();

    // Magazines
    if p.magazines.is_empty() {
        c.push(Severity::Error, Category::Magazines, None, "No magazine defined".into());
    }
    c.duplicates(Category::Magazines, p.magazines.iter().map(|m| m.data().name.as_str()));
    for (i, m) in p.magazines.iter().enumerate() {
        if m.data().accept.is_empty() {
            c.push(
                Severity::Warning,
                Category::Magazines,
                Some(i),
                format!("{}: accepts no ammunition model", m.data().name),
            );
        }
        for model in &m.data().accept {
            if !models.contains(model.as_str()) {
                c.push(
                    Severity::Warning,
                    Category::Magazines,
                    Some(i),
                    format!("{}: no ammunition has model '{model}'", m.data().name),
                );
            }
        }
        if m.data().capacity == 0 {
            c.push(
                Severity::Error,
                Category::Magazines,
                Some(i),
                format!("{}: capacity is 0", m.data().name),
            );
        }
    }
    let magazines: HashMap<&str, &crate::model::Magazine> =
        p.magazines.iter().map(|m| (m.data().name.as_str(), m)).collect();

    // Weapons
    if p.weapons.is_empty() {
        c.push(Severity::Error, Category::Weapons, None, "No weapon defined".into());
    }
    c.duplicates(Category::Weapons, p.weapons.iter().map(|w| w.gun().name.as_str()));
    for (i, w) in p.weapons.iter().enumerate() {
        let gun = w.gun();
        for model in &gun.amunitions {
            if !models.contains(model.as_str()) {
                c.push(
                    Severity::Warning,
                    Category::Weapons,
                    Some(i),
                    format!("{}: no ammunition has model '{model}'", gun.name),
                );
            }
        }
        for name in &gun.magazines {
            match magazines.get(name.as_str()) {
                None => c.push(
                    Severity::Error,
                    Category::Weapons,
                    Some(i),
                    format!("{}: unknown magazine '{name}'", gun.name),
                ),
                Some(m) => {
                    if !m.data().accept.iter().any(|a| gun.amunitions.contains(a)) {
                        c.push(
                            Severity::Warning,
                            Category::Weapons,
                            Some(i),
                            format!(
                                "{}: magazine '{name}' accepts none of the weapon ammunition models",
                                gun.name
                            ),
                        );
                    }
                }
            }
        }
        if gun.shots.is_empty() {
            c.push(
                Severity::Error,
                Category::Weapons,
                Some(i),
                format!("{}: no shot mode", gun.name),
            );
        }
        for shot in &gun.shots {
            c.sounds(Category::Weapons, Some(i), &gun.name, shot.sounds_ref());
            if shot.sounds_ref().is_empty() {
                c.push(
                    Severity::Warning,
                    Category::Weapons,
                    Some(i),
                    format!("{}: {:?} shot mode has no sound", gun.name, shot.kind()),
                );
            }
        }
        match &gun.reload_sound {
            Some(sound) => c.sounds(
                Category::Weapons,
                Some(i),
                &format!("{} reload sound", gun.name),
                std::slice::from_ref(sound),
            ),
            None => {
                if !c.sounds.contains(DEFAULT_RELOAD_SOUND) {
                    c.push(
                        Severity::Warning,
                        Category::Weapons,
                        Some(i),
                        format!(
                            "{}: no reload sound and default '{DEFAULT_RELOAD_SOUND}' missing",
                            gun.name
                        ),
                    );
                }
            }
        }
        if w.is_anti_tank() {
            if gun.range.is_none() {
                c.push(
                    Severity::Info,
                    Category::Weapons,
                    Some(i),
                    format!("{}: anti-tank weapon without range", gun.name),
                );
            }
            let has_warhead = p
                .ammunitions
                .iter()
                .any(|a| a.ammunition_type() == AmmunitionType::Warhead && gun.amunitions.contains(a.model()));
            if !has_warhead {
                c.push(
                    Severity::Warning,
                    Category::Weapons,
                    Some(i),
                    format!("{}: anti-tank weapon without warhead ammunition", gun.name),
                );
            }
        }
    }
    let weapon_names: BTreeSet<&str> = p.weapons.iter().map(|w| w.gun().name.as_str()).collect();

    // Grenades
    c.duplicates(Category::Grenades, p.grenades.iter().map(|g| g.name.as_str()));
    for (i, g) in p.grenades.iter().enumerate() {
        c.sounds(Category::Grenades, Some(i), &g.name, &g.sounds);
    }
    let grenade_names: BTreeSet<&str> = p.grenades.iter().map(|g| g.name.as_str()).collect();

    // Supports
    c.duplicates(Category::Supports, p.supports.iter().map(|s| s.name.as_str()));
    for (i, s) in p.supports.iter().enumerate() {
        if !shell_names.contains(s.shell.as_str()) {
            c.push(
                Severity::Error,
                Category::Supports,
                Some(i),
                format!("{}: unknown shell '{}'", s.name, s.shell),
            );
        }
    }

    // Vehicles
    c.duplicates(Category::Vehicles, p.vehicles.iter().map(|v| v.name.as_str()));
    for (i, v) in p.vehicles.iter().enumerate() {
        for shell in &v.compatible_shell {
            if !shell_names.contains(shell.as_str()) {
                c.push(
                    Severity::Error,
                    Category::Vehicles,
                    Some(i),
                    format!("{}: unknown shell '{shell}'", v.name),
                );
            }
        }
        c.sounds(Category::Vehicles, Some(i), &v.name, &v.fire_sounds);
    }
    let vehicle_names: BTreeSet<&str> = p.vehicles.iter().map(|v| v.name.as_str()).collect();

    // Illustrations
    for (label, sheet) in [
        ("ingame_squads", &p.illustrations.ingame_squads),
        ("ingame_individuals", &p.illustrations.ingame_individuals),
    ] {
        if !sheet.sprites.iter().any(|s| s == "default") {
            c.push(
                Severity::Error,
                Category::Illustrations,
                None,
                format!("{label}: no 'default' sprite"),
            );
        }
        if sheet.columns == 0 {
            c.push(
                Severity::Error,
                Category::Illustrations,
                None,
                format!("{label}: columns must be greater than 0"),
            );
        }
        let mut seen = BTreeSet::new();
        for (i, name) in sheet.sprites.iter().enumerate() {
            if !seen.insert(name) {
                c.push(
                    Severity::Error,
                    Category::Illustrations,
                    Some(i),
                    format!("{label}: duplicate sprite name '{name}'"),
                );
            }
        }
    }
    if p.dir.is_some() && !p.sprites.iter().any(|s| s == crate::model::ILLUSTRATIONS_PNG) {
        c.push(
            Severity::Warning,
            Category::Illustrations,
            None,
            format!("sprites/{} not found", crate::model::ILLUSTRATIONS_PNG),
        );
    }
    let squad_illus: BTreeSet<&str> = p
        .illustrations
        .ingame_squads
        .sprites
        .iter()
        .map(String::as_str)
        .collect();
    let indiv_illus: BTreeSet<&str> = p
        .illustrations
        .ingame_individuals
        .sprites
        .iter()
        .map(String::as_str)
        .collect();
    let ammo_names: BTreeSet<&str> = p.ammunitions.iter().map(|a| a.name()).collect();

    // Squads
    let mut labels = BTreeSet::new();
    for (i, s) in p.squads.iter().enumerate() {
        if !labels.insert(s.label.as_str()) {
            c.push(
                Severity::Error,
                Category::Squads,
                Some(i),
                format!("Duplicate squad label '{}'", s.label),
            );
        }
        if !squad_illus.contains(s.illustration.as_str()) {
            c.push(
                Severity::Warning,
                Category::Squads,
                Some(i),
                format!("{}: unknown squad illustration '{}'", s.label, s.illustration),
            );
        }
        if let Some(v) = &s.vehicle
            && !vehicle_names.contains(v.as_str())
        {
            c.push(
                Severity::Error,
                Category::Squads,
                Some(i),
                format!("{}: unknown vehicle '{v}'", s.label),
            );
        }
        for shells in &s.shells {
            if !shell_names.contains(shells.name.as_str()) {
                c.push(
                    Severity::Error,
                    Category::Squads,
                    Some(i),
                    format!("{}: unknown shell '{}'", s.label, shells.name),
                );
            }
            if let Some(v) = &s.vehicle
                && let Some(v) = p.vehicles.iter().find(|x| &x.name == v)
                && !v.compatible_shell.contains(&shells.name)
            {
                c.push(
                    Severity::Warning,
                    Category::Squads,
                    Some(i),
                    format!(
                        "{}: shell '{}' not compatible with vehicle '{}'",
                        s.label, shells.name, v.name
                    ),
                );
            }
        }
        if s.individuals.is_empty() {
            c.push(
                Severity::Error,
                Category::Squads,
                Some(i),
                format!("{}: no individual", s.label),
            );
        }
        for (j, ind) in s.individuals.iter().enumerate() {
            let who = format!("{} / individual #{}", s.label, j + 1);
            if !indiv_illus.contains(ind.illustration.as_str()) {
                c.push(
                    Severity::Warning,
                    Category::Squads,
                    Some(i),
                    format!("{who}: unknown illustration '{}'", ind.illustration),
                );
            }
            let mut carried: Vec<&str> = vec![];
            for weapon in [&ind.weapons.main, &ind.weapons.anti_tank].into_iter().flatten() {
                if !weapon_names.contains(weapon.as_str()) {
                    c.push(
                        Severity::Error,
                        Category::Squads,
                        Some(i),
                        format!("{who}: unknown weapon '{weapon}'"),
                    );
                } else {
                    carried.push(weapon);
                }
            }
            if let Some(at) = &ind.weapons.anti_tank
                && let Some(w) = p.weapons.iter().find(|w| &w.gun().name == at)
                && !w.is_anti_tank()
            {
                c.push(
                    Severity::Warning,
                    Category::Squads,
                    Some(i),
                    format!("{who}: anti_tank weapon '{at}' is a {}", w.weapon_type().name()),
                );
            }
            for grenade in &ind.weapons.grenades {
                if !grenade_names.contains(grenade.as_str()) {
                    c.push(
                        Severity::Error,
                        Category::Squads,
                        Some(i),
                        format!("{who}: unknown grenade '{grenade}'"),
                    );
                }
            }
            for mag in &ind.magazines {
                if !magazines.contains_key(mag.name.as_str()) {
                    c.push(
                        Severity::Error,
                        Category::Squads,
                        Some(i),
                        format!("{who}: unknown magazine '{}'", mag.name),
                    );
                    continue;
                }
                let fits = p
                    .weapons
                    .iter()
                    .filter(|w| carried.contains(&w.gun().name.as_str()))
                    .any(|w| w.gun().magazines.contains(&mag.name));
                if !fits {
                    c.push(
                        Severity::Warning,
                        Category::Squads,
                        Some(i),
                        format!("{who}: magazine '{}' fits none of its weapons", mag.name),
                    );
                }
                if let Some(ammo) = &mag.ammunition
                    && !ammo_names.contains(ammo.as_str())
                {
                    c.push(
                        Severity::Error,
                        Category::Squads,
                        Some(i),
                        format!("{who}: unknown ammunition '{ammo}'"),
                    );
                }
            }
        }
    }

    // Unused sounds (info)
    let used = sound_usages(p);
    for sound in &p.sounds {
        if !used.contains_key(sound.as_str()) && sound != DEFAULT_RELOAD_SOUND {
            c.push(
                Severity::Info,
                Category::Sounds,
                p.sounds.iter().position(|s| s == sound),
                format!("Sound '{sound}' is not used"),
            );
        }
    }

    c.issues.sort_by_key(|i| i.severity);
    c.issues
}

pub const DEFAULT_RELOAD_SOUND: &str = "ReloadGeneric1.ogg";

/// Item reference: category and index in its list
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ItemRef {
    pub category: Category,
    pub index: usize,
}

/// Who uses each sound
pub fn sound_usages(p: &ModProject) -> BTreeMap<String, Vec<(ItemRef, String)>> {
    let mut map: BTreeMap<String, Vec<(ItemRef, String)>> = BTreeMap::new();
    let mut add = |sound: &str, category: Category, index: usize, owner: String| {
        map.entry(sound.to_string())
            .or_default()
            .push((ItemRef { category, index }, owner));
    };
    let g = &p.mod_ron.sound_groups_names;
    for (label, list) in [
        ("die", &g.die),
        ("bullet_impact_ground", &g.bullet_impact_ground),
        ("bullet_wall_impact", &g.bullet_wall_impact),
        ("bullet_metal_impact", &g.bullet_metal_impact),
        ("unpin_grenade", &g.unpin_grenade),
        ("ambient", &g.ambient),
    ] {
        for s in list {
            add(s, Category::Mod, 0, format!("sound group {label}"));
        }
    }
    for (label, one) in [
        ("main_click", &g.main_click),
        ("secondary_click", &g.secondary_click),
        ("deployment_start", &g.deployment_start),
        ("fight_start", &g.fight_start),
    ] {
        if let Some(s) = one {
            add(s, Category::Mod, 0, format!("sound group {label}"));
        }
    }
    for (i, w) in p.weapons.iter().enumerate() {
        for shot in &w.gun().shots {
            for s in shot.sounds_ref() {
                add(s, Category::Weapons, i, format!("{} ({:?})", w.gun().name, shot.kind()));
            }
        }
        if let Some(s) = &w.gun().reload_sound {
            add(s, Category::Weapons, i, format!("{} (reload)", w.gun().name));
        }
    }
    for (i, s) in p.shells.iter().enumerate() {
        for snd in &s.sounds {
            add(snd, Category::Shells, i, s.name.clone());
        }
    }
    for (i, g) in p.grenades.iter().enumerate() {
        for snd in &g.sounds {
            add(snd, Category::Grenades, i, g.name.clone());
        }
    }
    for (i, v) in p.vehicles.iter().enumerate() {
        for snd in &v.fire_sounds {
            add(snd, Category::Vehicles, i, v.name.clone());
        }
    }
    map
}

/// Graph of relations between mod items
#[derive(Debug, Default)]
pub struct Relations {
    /// (from, to, label)
    pub edges: Vec<(ItemRef, ItemRef, &'static str)>,
}

impl Relations {
    pub fn build(p: &ModProject) -> Self {
        let mut edges = vec![];
        let find = |cat: Category, name: &str| -> Option<ItemRef> {
            let index = match cat {
                Category::Ammunitions => p.ammunitions.iter().position(|a| a.name() == name),
                Category::Magazines => p.magazines.iter().position(|m| m.data().name == name),
                Category::Shells => p.shells.iter().position(|s| s.name == name),
                Category::Weapons => p.weapons.iter().position(|w| w.gun().name == name),
                Category::Grenades => p.grenades.iter().position(|g| g.name == name),
                Category::Vehicles => p.vehicles.iter().position(|v| v.name == name),
                Category::Natures => p.natures.iter().position(|n| n.name == name),
                _ => None,
            }?;
            Some(ItemRef {
                category: cat,
                index,
            })
        };
        let r = |category, index| ItemRef { category, index };

        for (i, w) in p.weapons.iter().enumerate() {
            for model in &w.gun().amunitions {
                for (j, a) in p.ammunitions.iter().enumerate() {
                    if a.model() == model {
                        edges.push((r(Category::Weapons, i), r(Category::Ammunitions, j), "fires"));
                    }
                }
            }
            for m in &w.gun().magazines {
                if let Some(to) = find(Category::Magazines, m) {
                    edges.push((r(Category::Weapons, i), to, "loads"));
                }
            }
        }
        for (i, m) in p.magazines.iter().enumerate() {
            for model in &m.data().accept {
                for (j, a) in p.ammunitions.iter().enumerate() {
                    if a.model() == model {
                        edges.push((r(Category::Magazines, i), r(Category::Ammunitions, j), "holds"));
                    }
                }
            }
        }
        for (i, a) in p.ammunitions.iter().enumerate() {
            if let Some(shell) = a.shell_name()
                && let Some(to) = find(Category::Shells, shell)
            {
                edges.push((r(Category::Ammunitions, i), to, "explodes as"));
            }
        }
        for (i, s) in p.supports.iter().enumerate() {
            if let Some(to) = find(Category::Shells, &s.shell) {
                edges.push((r(Category::Supports, i), to, "fires"));
            }
        }
        for (i, v) in p.vehicles.iter().enumerate() {
            for shell in &v.compatible_shell {
                if let Some(to) = find(Category::Shells, shell) {
                    edges.push((r(Category::Vehicles, i), to, "fires"));
                }
            }
        }
        for (i, n) in p.natures.iter().enumerate() {
            if let Some(alter) = &n.destruction_alter
                && let Some(to) = find(Category::Natures, alter)
            {
                edges.push((r(Category::Natures, i), to, "destroyed into"));
            }
        }
        for (i, s) in p.squads.iter().enumerate() {
            let from = r(Category::Squads, i);
            if let Some(v) = &s.vehicle
                && let Some(to) = find(Category::Vehicles, v)
            {
                edges.push((from, to, "drives"));
            }
            for shells in &s.shells {
                if let Some(to) = find(Category::Shells, &shells.name) {
                    edges.push((from, to, "carries"));
                }
            }
            for ind in &s.individuals {
                for w in [&ind.weapons.main, &ind.weapons.anti_tank].into_iter().flatten() {
                    if let Some(to) = find(Category::Weapons, w) {
                        edges.push((from, to, "armed with"));
                    }
                }
                for g in &ind.weapons.grenades {
                    if let Some(to) = find(Category::Grenades, g) {
                        edges.push((from, to, "throws"));
                    }
                }
                for m in &ind.magazines {
                    if let Some(to) = find(Category::Magazines, &m.name) {
                        edges.push((from, to, "carries"));
                    }
                }
            }
        }
        edges.sort();
        edges.dedup();
        Self { edges }
    }

    pub fn outgoing(&self, item: ItemRef) -> impl Iterator<Item = &(ItemRef, ItemRef, &'static str)> {
        self.edges.iter().filter(move |e| e.0 == item)
    }

    pub fn incoming(&self, item: ItemRef) -> impl Iterator<Item = &(ItemRef, ItemRef, &'static str)> {
        self.edges.iter().filter(move |e| e.1 == item)
    }
}

/// Load the current (possibly unsaved) state with the game loader (`oc_mod::Mod::load`): RON
/// files are written into a temporary directory linking to the mod sounds and sprites.
pub fn game_check(project: &ModProject) -> Result<String, String> {
    use crate::model::FileKind;
    let result = (|| -> anyhow::Result<String> {
        let tmp = std::env::temp_dir().join(format!(
            "oc_mod_builder_check_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or_default()
        ));
        std::fs::create_dir_all(&tmp)?;
        let cleanup = |tmp: &std::path::Path| {
            let _ = std::fs::remove_dir_all(tmp);
        };
        for kind in FileKind::ALL {
            let text = match project.broken.get(&kind) {
                Some(b) => b.text.clone(),
                None => project.file_text(kind)?,
            };
            std::fs::write(tmp.join(kind.file_name()), text)?;
        }
        for sub in ["sounds", "sprites"] {
            let source = project
                .dir
                .as_ref()
                .map(|d| d.join(sub))
                .and_then(|d| d.canonicalize().ok());
            match source {
                Some(source) => std::os::unix::fs::symlink(&source, tmp.join(sub))?,
                None => std::fs::create_dir_all(tmp.join(sub))?,
            }
        }
        let result = oc_mod::Mod::load(&tmp, None);
        cleanup(&tmp);
        let mod_ = result.map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(format!(
            "Game loader OK: {} weapons, {} magazines, {} ammunitions, {} shells, {} vehicles, {} squads, {} sounds",
            mod_.weapons.len(),
            mod_.magazines.len(),
            mod_.ammunitions.len(),
            mod_.shells.len(),
            mod_.vehicles.len(),
            mod_.squads.len(),
            mod_.sounds.len()
        ))
    })();
    result.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn std1_has_no_error() {
        let path = crate::model::mod_dir("std1");
        let p = ModProject::load(&path).unwrap();
        let errors: Vec<_> = validate(&p)
            .into_iter()
            .filter(|i| i.severity == Severity::Error)
            .collect();
        assert!(errors.is_empty(), "{errors:#?}");
        let relations = Relations::build(&p);
        assert!(!relations.edges.is_empty());
    }

    #[test]
    fn game_check_std1_then_broken_reference() {
        let path = crate::model::mod_dir("std1");
        let mut p = ModProject::load(&path).unwrap();
        game_check(&p).unwrap();
        p.supports[0].shell = "Unknown shell".into();
        let error = game_check(&p).unwrap_err();
        assert!(error.contains("Unknown shell"), "{error}");
        assert!(validate(&p).iter().any(|i| i.severity == Severity::Error));
    }
}
