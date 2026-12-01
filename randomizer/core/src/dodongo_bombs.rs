//! Dodongo's Cavern entrance boulder. The WallCrack inheritance approach is
//! adapted from Goggles of Truth (Apache-2.0), src/generator/qol.zig.
use std::path::Path;

use crate::byml::{Byml, Node};
use crate::error::{Error, Res};
use crate::pickup_pack::rows;
use crate::romfs::Romfs;
use crate::sarc;
use crate::staging::{self, Out};

pub const SETTING: &str = "dodongo_bag_bombs";
const BOULDER: &str = "Obj_DeathMtTrail_BrokenRock_A_01";
const ROCK: &str = "WallCrack";
const PACK: &str = "Pack/Actor/Obj_DeathMtTrail_BrokenRock_A_01.pack.zs";
const DONOR_PACK: &str = "Pack/Actor/WallCrack.pack.zs";
const PARAM: &str = "Actor/Obj_DeathMtTrail_BrokenRock_A_01.engine__actor__ActorParam.bgyml";
const DONOR_PARAM: &str = "Actor/WallCrack.engine__actor__ActorParam.bgyml";
const PARENT: &str = "Work/Actor/WallCrack.engine__actor__ActorParam.gyml";

pub fn stage(rf: &mut Romfs, work: &Path, out: &mut Vec<Out>) -> Res<()> {
    let donor = sarc::parse(&rf.read_zs(DONOR_PACK)?)?;
    if sarc::get(&donor, DONOR_PARAM).is_none() {
        return Err(Error::Format(
            "Dodongo bomb patch: WallCrack has no ActorParam",
        ));
    }

    // Keep the boulder's own model, death procedure, cutscene and map logic.
    // The parent supplies the missing life and damage components as a group.
    staging::edit_staged(rf, out, work, PACK, true, |raw| {
        let mut entries = sarc::parse(raw)?;
        let entry = entries
            .iter_mut()
            .find(|entry| entry.name == PARAM)
            .ok_or(Error::Format(
                "Dodongo bomb patch: boulder has no ActorParam",
            ))?;
        let mut actor = Byml::parse(&entry.data)?;
        let components = actor.root.get("Components").ok_or(Error::Format(
            "Dodongo bomb patch: boulder has no components",
        ))?;
        let expected_death = components
            .get("DeathRef")
            .and_then(Node::as_str)
            .is_some_and(|name| name.contains("CrackObjectCommon"));
        if !expected_death
            || actor.root.get("$parent").is_some()
            || components.get("LifeRef").is_some()
        {
            return Err(Error::Format(
                "Dodongo bomb patch: unexpected boulder components",
            ));
        }
        actor.root.set("$parent", Node::Str(PARENT.to_string()));
        entry.data = actor.write()?;
        for file in donor {
            if sarc::get(&entries, &file.name).is_none() {
                entries.push(file);
            }
        }
        sarc::write(&entries)
    })?;

    staging::edit_staged(rf, out, work, rows::ACTOR_INFO, true, |raw| {
        let mut table = Byml::parse(raw)?;
        let donor = rows::need(&table, ROCK, rows::ACTOR_INFO)?;
        let mut boulder = rows::need(&table, BOULDER, rows::ACTOR_INFO)?.clone();
        for key in ["InstanceHeapSize", "PreActorRenderInfoHeapSize"] {
            if let Some(needed) = donor.get(key) {
                let bytes = |node: &Node| match node {
                    Node::I32(n) => i64::from(*n),
                    Node::U32(n) => i64::from(*n),
                    _ => 0,
                };
                if boulder.get(key).map_or(0, bytes) < bytes(needed) {
                    boulder.set(key, needed.clone());
                }
            }
        }
        rows::insert(&mut table, boulder)?;
        table.write()
    })
}
