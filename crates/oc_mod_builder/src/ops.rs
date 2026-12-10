//! Generic list operations and reference aware renaming

use crate::{model::*, validate::Category};

macro_rules! on_vec {
    ($p:expr, $cat:expr, $v:ident => $body:expr, $default:expr) => {
        match $cat {
            Category::Natures => {
                let $v = &mut $p.natures;
                $body
            }
            Category::Ammunitions => {
                let $v = &mut $p.ammunitions;
                $body
            }
            Category::Magazines => {
                let $v = &mut $p.magazines;
                $body
            }
            Category::Shells => {
                let $v = &mut $p.shells;
                $body
            }
            Category::Weapons => {
                let $v = &mut $p.weapons;
                $body
            }
            Category::Grenades => {
                let $v = &mut $p.grenades;
                $body
            }
            Category::Supports => {
                let $v = &mut $p.supports;
                $body
            }
            Category::Vehicles => {
                let $v = &mut $p.vehicles;
                $body
            }
            Category::Squads => {
                let $v = &mut $p.squads;
                $body
            }
            _ => $default,
        }
    };
}

pub fn is_list(category: Category) -> bool {
    !matches!(
        category,
        Category::Mod | Category::Illustrations | Category::Sounds | Category::Sprites
    )
}

pub fn len(p: &mut ModProject, category: Category) -> usize {
    on_vec!(p, category, v => v.len(), 0)
}

pub fn remove(p: &mut ModProject, category: Category, index: usize) {
    on_vec!(p, category, v => if index < v.len() { v.remove(index); }, ())
}

pub fn swap(p: &mut ModProject, category: Category, a: usize, b: usize) {
    on_vec!(p, category, v => if a < v.len() && b < v.len() { v.swap(a, b); }, ())
}

pub fn duplicate(p: &mut ModProject, category: Category, index: usize) -> Option<usize> {
    let done = on_vec!(p, category, v => {
        if index < v.len() {
            let copy = v[index].clone();
            v.insert(index + 1, copy);
            true
        } else {
            false
        }
    }, false);
    if !done {
        return None;
    }
    let name = format!("{} (copy)", get_name(p, category, index)?);
    set_name(p, category, index + 1, name);
    Some(index + 1)
}

/// Add a new item; returns its index
pub fn add(p: &mut ModProject, category: Category) -> Option<usize> {
    let existing: Vec<String> = (0..len(p, category))
        .filter_map(|i| get_name(p, category, i))
        .collect();
    let mut name = format!("New {}", category.label().trim_end_matches('s').to_lowercase());
    let base = name.clone();
    let mut n = 2;
    while existing.contains(&name) {
        name = format!("{base} {n}");
        n += 1;
    }
    match category {
        Category::Natures => p.natures.push(new_nature(&name)),
        Category::Ammunitions => p.ammunitions.push(new_ammunition(&name)),
        Category::Magazines => p.magazines.push(new_magazine(&name)),
        Category::Shells => p.shells.push(new_shell(&name)),
        Category::Weapons => p.weapons.push(new_weapon(&name)),
        Category::Grenades => p.grenades.push(new_grenade(&name)),
        Category::Supports => p.supports.push(new_support(&name)),
        Category::Vehicles => {
            let row = p.vehicles.iter().map(|v| v.row + 1).max().unwrap_or(0);
            p.vehicles.push(new_vehicle(&name, row))
        }
        Category::Squads => p.squads.push(new_squad(&name)),
        _ => return None,
    }
    Some(len(p, category) - 1)
}

pub fn get_name(p: &ModProject, category: Category, i: usize) -> Option<String> {
    Some(match category {
        Category::Natures => p.natures.get(i)?.name.clone(),
        Category::Ammunitions => p.ammunitions.get(i)?.name().to_string(),
        Category::Magazines => p.magazines.get(i)?.data().name.clone(),
        Category::Shells => p.shells.get(i)?.name.clone(),
        Category::Weapons => p.weapons.get(i)?.gun().name.clone(),
        Category::Grenades => p.grenades.get(i)?.name.clone(),
        Category::Supports => p.supports.get(i)?.name.clone(),
        Category::Vehicles => p.vehicles.get(i)?.name.clone(),
        Category::Squads => p.squads.get(i)?.label.clone(),
        _ => return None,
    })
}

fn set_name(p: &mut ModProject, category: Category, i: usize, name: String) {
    match category {
        Category::Natures => p.natures[i].name = name,
        Category::Ammunitions => *p.ammunitions[i].name_mut() = name,
        Category::Magazines => p.magazines[i].data_mut().name = name,
        Category::Shells => p.shells[i].name = name,
        Category::Weapons => p.weapons[i].gun_mut().name = name,
        Category::Grenades => p.grenades[i].name = name,
        Category::Supports => p.supports[i].name = name,
        Category::Vehicles => p.vehicles[i].name = name,
        Category::Squads => p.squads[i].label = name,
        _ => {}
    }
}

fn replace(value: &mut String, old: &str, new: &str, count: &mut usize) {
    if value == old {
        *value = new.to_string();
        *count += 1;
    }
}

fn replace_opt(value: &mut Option<String>, old: &str, new: &str, count: &mut usize) {
    if let Some(v) = value {
        replace(v, old, new, count);
    }
}

fn replace_all(values: &mut [String], old: &str, new: &str, count: &mut usize) {
    for v in values {
        replace(v, old, new, count);
    }
}

/// Rename item and every reference to it. Returns updated references count.
pub fn rename(p: &mut ModProject, category: Category, index: usize, new: &str) -> usize {
    let Some(old) = get_name(p, category, index) else {
        return 0;
    };
    set_name(p, category, index, new.to_string());
    let mut n = 0;
    let c = &mut n;
    match category {
        Category::Natures => {
            for x in &mut p.natures {
                replace_opt(&mut x.destruction_alter, &old, new, c);
            }
        }
        Category::Ammunitions => {
            for s in &mut p.squads {
                for ind in &mut s.individuals {
                    for m in &mut ind.magazines {
                        replace_opt(&mut m.ammunition, &old, new, c);
                    }
                }
            }
        }
        Category::Magazines => {
            for w in &mut p.weapons {
                replace_all(&mut w.gun_mut().magazines, &old, new, c);
            }
            for s in &mut p.squads {
                for ind in &mut s.individuals {
                    for m in &mut ind.magazines {
                        replace(&mut m.name, &old, new, c);
                    }
                }
            }
        }
        Category::Shells => {
            for a in &mut p.ammunitions {
                if let Some(shell) = a.shell_name_mut() {
                    replace(shell, &old, new, c);
                }
            }
            for s in &mut p.supports {
                replace(&mut s.shell, &old, new, c);
            }
            for v in &mut p.vehicles {
                replace_all(&mut v.compatible_shell, &old, new, c);
            }
            for s in &mut p.squads {
                for shells in &mut s.shells {
                    replace(&mut shells.name, &old, new, c);
                }
            }
        }
        Category::Weapons => {
            for s in &mut p.squads {
                for ind in &mut s.individuals {
                    replace_opt(&mut ind.weapons.main, &old, new, c);
                    replace_opt(&mut ind.weapons.anti_tank, &old, new, c);
                }
            }
        }
        Category::Grenades => {
            for s in &mut p.squads {
                for ind in &mut s.individuals {
                    replace_all(&mut ind.weapons.grenades, &old, new, c);
                }
            }
        }
        Category::Vehicles => {
            for s in &mut p.squads {
                replace_opt(&mut s.vehicle, &old, new, c);
            }
        }
        _ => {}
    }
    n
}

/// Rename an ammunition model everywhere (ammunitions, magazines accept, weapons amunitions)
pub fn rename_model(p: &mut ModProject, old: &str, new: &str) -> usize {
    let mut n = 0;
    for a in &mut p.ammunitions {
        replace(a.model_mut(), old, new, &mut n);
    }
    for m in &mut p.magazines {
        replace_all(&mut m.data_mut().accept, old, new, &mut n);
    }
    for w in &mut p.weapons {
        replace_all(&mut w.gun_mut().amunitions, old, new, &mut n);
    }
    n
}

/// Rename a sound reference everywhere
pub fn rename_sound(p: &mut ModProject, old: &str, new: &str) -> usize {
    let mut n = 0;
    let c = &mut n;
    let g = &mut p.mod_ron.sound_groups_names;
    for list in [
        &mut g.die,
        &mut g.bullet_impact_ground,
        &mut g.bullet_wall_impact,
        &mut g.bullet_metal_impact,
        &mut g.unpin_grenade,
        &mut g.ambient,
    ] {
        replace_all(list, old, new, c);
    }
    for one in [
        &mut g.main_click,
        &mut g.secondary_click,
        &mut g.deployment_start,
        &mut g.fight_start,
    ] {
        replace_opt(one, old, new, c);
    }
    for w in &mut p.weapons {
        let gun = w.gun_mut();
        for s in &mut gun.shots {
            replace_all(s.sounds_mut(), old, new, c);
        }
        replace_opt(&mut gun.reload_sound, old, new, c);
    }
    for s in &mut p.shells {
        replace_all(&mut s.sounds, old, new, c);
    }
    for g in &mut p.grenades {
        replace_all(&mut g.sounds, old, new, c);
    }
    for v in &mut p.vehicles {
        replace_all(&mut v.fire_sounds, old, new, c);
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rename_magazine_updates_references() {
        let path = crate::model::mod_dir("std1");
        let mut p = ModProject::load(&path).unwrap();
        let i = p.magazines.iter().position(|m| m.data().name == "Sten32x").unwrap();
        let n = rename(&mut p, Category::Magazines, i, "Sten32x_renamed");
        assert!(n >= 2);
        let errors: Vec<_> = crate::validate::validate(&p)
            .into_iter()
            .filter(|i| i.severity == crate::validate::Severity::Error)
            .collect();
        assert!(errors.is_empty(), "{errors:#?}");
    }
}

#[cfg(test)]
mod list_tests {
    use super::*;

    #[test]
    fn add_duplicate_rename_remove_every_category() {
        let mut p = ModProject::load(&crate::model::mod_dir("std1")).unwrap();
        for category in [
            Category::Natures,
            Category::Ammunitions,
            Category::Magazines,
            Category::Shells,
            Category::Weapons,
            Category::Grenades,
            Category::Supports,
            Category::Vehicles,
            Category::Squads,
        ] {
            let before = len(&mut p, category);
            let i = add(&mut p, category).unwrap();
            let j = duplicate(&mut p, category, i).unwrap();
            assert_eq!(len(&mut p, category), before + 2);
            rename(&mut p, category, j, "Renamed item");
            assert_eq!(get_name(&p, category, j).unwrap(), "Renamed item");
            remove(&mut p, category, j);
            remove(&mut p, category, i);
            assert_eq!(len(&mut p, category), before, "{category:?}");
        }
        crate::validate::game_check(&p).unwrap();
    }
}
