use crate::error::{Error, Res};
use crate::progressive::Size;
use crate::slice::data::Data;
use crate::slice::support::{Keep, Plan};
use crate::world::{LocId, Placement, World};

pub const SETTING: &str = "key_ring_dungeons";
pub const KIND: &str = "KeyRing";

pub struct Ring {
    pub dungeon: &'static str,
    pub folder: &'static str,
    pub route: &'static str,
    pub name: &'static str,
    pub key: &'static str,
}

macro_rules! ring {
    ($label:literal, $folder:literal) => {
        Ring {
            dungeon: $label,
            folder: $folder,
            route: concat!("Ring_", $folder),
            name: concat!("Key Ring (", $label, ")"),
            key: concat!("Small Key (", $label, ")"),
        }
    };
}

pub const RINGS: [Ring; 8] = [
    ring!("Forest Temple", "ForestTemple"),
    ring!("Fire Temple", "FireTemple"),
    ring!("Water Temple", "WaterTemple"),
    ring!("Shadow Temple", "ShadowTemple"),
    ring!("Spirit Temple", "SpiritTemple"),
    ring!("Bottom of the Well", "BottomOfTheWell"),
    ring!("Gerudo Training Ground", "GerudoTrainingGround"),
    ring!("Ganons Castle", "InsideGanonCastle"),
];

pub fn by_name(name: &str) -> Option<&'static Ring> {
    RINGS.iter().find(|ring| ring.name == name)
}

pub fn by_route(route: &str) -> Option<&'static Ring> {
    RINGS.iter().find(|ring| ring.route == route)
}

pub fn selected(p: &Plan, ring: &Ring) -> bool {
    p.key_rings.iter().any(|folder| folder == ring.folder)
}

pub fn allowed(d: &Data, w: &World, p: &Plan, ring: &Ring, loc: LocId) -> bool {
    let l = &w.locs[loc];
    let region = &w.regions[l.region];
    selected(p, ring)
        && match p.keys.small {
            Keep::Dungeon => region.dungeon.as_deref() == Some(ring.dungeon),
            Keep::AnyDungeon => region.dungeon.is_some(),
            Keep::Anywhere => true,
            _ => false,
        }
        && d.flow.by_name(&l.name).is_none()
        && l.name != crate::slice::treasure::LOC
        && !d.special(&l.name)
        && !d.keeps_event(&l.name)
        && d.cat
            .by_name(&l.name)
            .is_some_and(|entry| entry.kind == "chest")
}

pub fn counts(d: &Data, p: &Plan, locations: &[&str]) -> Res<Vec<(&'static Ring, u32)>> {
    RINGS
        .iter()
        .filter(|ring| selected(p, ring))
        .map(|ring| {
            let count = locations
                .iter()
                .filter(|loc| d.vanilla_of(loc) == Some(ring.key))
                .count() as u32;
            if count == 0 {
                return Err(Error::Msg(format!(
                    "{} has no small keys in the selected shuffle pool",
                    ring.name
                )));
            }
            Ok((ring, count))
        })
        .collect()
}

pub fn configure(w: &mut World, counts: &[(&Ring, u32)]) -> Res<()> {
    for (ring, count) in counts {
        let id = w
            .item(ring.name)
            .ok_or_else(|| Error::Msg(format!("missing logic item {}", ring.name)))?;
        let key = w
            .item(ring.key)
            .ok_or_else(|| Error::Msg(format!("missing logic item {}", ring.key)))?;
        w.item_grants.insert(id, (key, *count));
    }
    Ok(())
}

pub fn collapse(w: &World, p: &Plan, free: &[LocId], pool: &mut Placement, junk: usize) -> Res<()> {
    for ring in RINGS.iter().filter(|ring| selected(p, ring)) {
        let key = w
            .item(ring.key)
            .ok_or_else(|| Error::Msg(format!("missing logic item {}", ring.key)))?;
        let item = w
            .item(ring.name)
            .ok_or_else(|| Error::Msg(format!("missing logic item {}", ring.name)))?;
        let sources = free
            .iter()
            .copied()
            .filter(|loc| pool.get(*loc) == Some(key))
            .collect::<Vec<_>>();
        let mut first = true;
        for loc in sources {
            pool.put(loc, if first { item } else { junk });
            first = false;
        }
        if first {
            return Err(Error::Msg(format!(
                "{} has no key copies to combine",
                ring.name
            )));
        }
    }
    Ok(())
}

pub fn stage(
    rf: &mut crate::romfs::Romfs,
    late: &mut Vec<crate::staging::Out>,
    counts: &[(&Ring, u32)],
) -> Res<()> {
    if counts.is_empty() {
        return Ok(());
    }
    for size in [Size::Small, Size::Big] {
        crate::dungeon_grant::merge(rf, late, size.flow(), |raw| {
            let mut file = crate::bfevfl::Bf::parse(raw)?;
            let flow = file
                .flows
                .first_mut()
                .ok_or(Error::Format("key rings: missing chest flow"))?;
            for (ring, count) in counts {
                crate::dungeon_credit::credit_count(flow, ring.folder, ring.route, *count as i32)?;
            }
            file.write()
        })?;
    }
    for table in [
        crate::progressive::SETTING_TABLE,
        crate::progressive::ANALYZED_TABLE,
    ] {
        crate::dungeon_grant::merge(rf, late, table, |raw| {
            let mut data = crate::byml::Byml::parse(raw)?;
            for size in [Size::Small, Size::Big] {
                let rows = counts
                    .iter()
                    .map(|(ring, _)| {
                        let entry = (table == crate::progressive::SETTING_TABLE)
                            .then(|| crate::dungeon_credit::entry_name(ring.route));
                        (crate::dungeon_credit::event_name(ring.route, size), entry)
                    })
                    .collect::<Vec<_>>();
                crate::progressive::add_rows(&mut data, size.template(), &rows)?;
            }
            data.write()
        })?;
    }
    Ok(())
}

pub fn validate_seed(
    d: &Data,
    seed: &crate::settings::seed::SeedFile,
    rings: &[(&Ring, u32)],
) -> Res<()> {
    for ring in &RINGS {
        let locations = seed
            .placements
            .iter()
            .filter(|(_, item)| item.as_str() == ring.name);
        let mut placed = 0;
        for (loc, _) in locations {
            placed += 1;
            if d.flow.by_name(loc).is_some()
                || d.keeps_event(loc)
                || d.special(loc)
                || loc == crate::slice::treasure::LOC
                || !d
                    .cat
                    .by_name(loc)
                    .is_some_and(|entry| entry.kind == "chest")
            {
                return Err(Error::Msg(format!(
                    "{} cannot be built at {loc}",
                    ring.name
                )));
            }
        }
        let expected = usize::from(rings.iter().any(|(active, _)| active.folder == ring.folder));
        if placed != expected {
            return Err(Error::Msg(format!(
                "{} needs {expected} placements, found {placed}",
                ring.name
            )));
        }
    }
    Ok(())
}

pub fn stage_text(
    rf: &mut crate::romfs::Romfs,
    late: &mut Vec<crate::staging::Out>,
    work: &std::path::Path,
    counts: &[(&Ring, u32)],
) -> Res<()> {
    if counts.is_empty() {
        return Ok(());
    }
    for file in crate::hints::languages(rf)? {
        crate::story_skip::stage_late_file(rf, late, work, &file, |raw| {
            let mut archive = crate::sarc::parse(raw)?;
            let entry = crate::sarc::get(&archive, crate::dungeon_text::FILE)
                .ok_or(Error::Format("key rings: missing item message table"))?;
            let mut book = crate::msbt::parse(&entry.data)?;
            for (ring, count) in counts {
                let message = format!(
                    "{}
{} small keys",
                    ring.name, count
                );
                book.put_markup(&crate::dungeon_text::label(ring.route), &message)?;
            }
            crate::sarc::set(&mut archive, crate::dungeon_text::FILE, book.write()?);
            crate::sarc::write(&archive)
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::Search;
    use crate::settings::{Settings, Value};

    #[test]
    fn ring_collapses_only_its_dungeons_shuffled_keys() {
        let data = Data::load().unwrap();
        let mut settings = Settings::default();
        let ring = &RINGS[0];
        settings.set(SETTING, Value::set(&[ring.folder])).unwrap();
        let plan = crate::slice::support::plan(&settings).unwrap();
        let mut world = crate::slice::logic::world_with(&data, &plan.logic()).unwrap();
        let vanilla = crate::slice::fill::vanilla_place(&world, &data).unwrap();
        let free = crate::slice::pick::pick(&data, &world, &plan).free;
        let names = free
            .iter()
            .map(|loc| world.locs[*loc].name.as_str())
            .collect::<Vec<_>>();
        let rings = counts(&data, &plan, &names).unwrap();
        assert_eq!(rings.len(), 1);
        configure(&mut world, &rings).unwrap();
        let key_id = world.item(ring.key).unwrap();
        let ring_id = world.item(ring.name).unwrap();
        let junk = world.item("Rupee (1)").unwrap();
        let mut pool = vanilla.clone();
        collapse(&world, &plan, &free, &mut pool, junk).unwrap();
        assert_eq!(
            free.iter()
                .filter(|&&loc| pool.get(loc) == Some(ring_id))
                .count(),
            1
        );
        assert!(free.iter().all(|&loc| pool.get(loc) != Some(key_id)));
        let mut search = Search::new(&world);
        let start = search.cnt[key_id];
        search.add(ring_id, 1);
        assert_eq!(search.cnt[key_id], start + rings[0].1);
        search.remove(ring_id);
        assert_eq!(search.cnt[key_id], start);
    }
}
