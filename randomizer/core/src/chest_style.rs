//! Select the finish after reward and event patches have seen the ordinary chest actors.
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::byml::{Byml, Node};
use crate::chest_size::{PAIRS, Want};
use crate::error::{Error, Res};
use crate::pickup_pack::rows;
use crate::placement::hash_of;
use crate::romfs::Romfs;
use crate::settings::seed::SeedFile;
use crate::slice::data::{Data, Item};
use crate::staging::{self, Out};
use crate::{sarc, song_models::rename, tex::repaint, zs};

const DONOR: &str = "Obj_TBox_A_01";
const DONOR_PROJECT: &str = "Obj_TBox_A";
const DONOR_ALBEDO: &str = "Mt_Obj_TBox_A_01_Alb";

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Style {
    Key,
    Piece,
    Container,
    Skull,
    Boss,
}

impl Style {
    pub fn of(item: &Item) -> Option<Self> {
        match item.kind.as_str() {
            "BossKey" | "GanonBossKey" => Some(Self::Boss),
            "SmallKey"
            | "KeyRing"
            | "SmallKeyRing"
            | "HideoutSmallKey"
            | "HideoutSmallKeyRing"
            | "TCGSmallKey"
            | "TCGSmallKeyRing" => Some(Self::Key),
            _ if item.name == "Gold Skulltula Token" => Some(Self::Skull),
            _ if item.name == "Heart Container" => Some(Self::Container),
            _ if item.name.starts_with("Piece of Heart") => Some(Self::Piece),
            _ => None,
        }
    }

    fn variant(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Key => Some(("Obj_TBox_A_KY", "Obj_TBox_K")),
            Self::Piece => Some(("Obj_TBox_A_HP", "Obj_TBox_P")),
            Self::Container => Some(("Obj_TBox_A_HT", "Obj_TBox_H")),
            Self::Skull => Some(("Obj_TBox_A_GS", "Obj_TBox_G")),
            Self::Boss => None,
        }
    }

    fn target(self, actor: &str) -> Option<&'static str> {
        if self == Self::Boss {
            return PAIRS
                .iter()
                .any(|&(_, big)| actor == big)
                .then_some("Obj_TBox_A_03_NoBake");
        }
        PAIRS
            .iter()
            .any(|&(small, _)| actor == small)
            .then(|| self.variant().unwrap().0)
    }

    fn paint(self, [r, _, b]: [u8; 3]) -> [u8; 3] {
        let grain = f32::from(r) / 255.0;
        let gold = [
            118.0 + 137.0 * grain,
            76.0 + 124.0 * grain,
            18.0 + 69.0 * grain,
        ];
        let silver = 132.0 + grain * 123.0;
        let silver = [silver * 0.97, silver, (silver * 1.03).min(255.0)];
        let red = [
            39.0 + grain * 183.0,
            6.0 + grain * 32.0,
            12.0 + grain * 49.0,
        ];
        let charcoal = 8.0 + grain * 32.0;
        let (wood, trim) = match self {
            Self::Skull => ([charcoal, charcoal * 0.98, charcoal * 0.96], gold),
            Self::Key => (
                [
                    94.0 + grain * 157.0,
                    68.0 + grain * 152.0,
                    40.0 + grain * 135.0,
                ],
                silver,
            ),
            Self::Piece => (red, silver),
            Self::Container => (red, gold),
            Self::Boss => unreachable!("the ornate chest uses the original texture"),
        };
        let wood_weight = ((f32::from(r.saturating_sub(b)) - 26.0) / 36.0).clamp(0.0, 1.0);
        std::array::from_fn(|i| (trim[i] * (1.0 - wood_weight) + wood[i] * wood_weight) as u8)
    }
}

pub fn stage(
    rf: &mut Romfs,
    work: &Path,
    d: &Data,
    seed: &SeedFile,
    sizes: &BTreeMap<u64, Want>,
) -> Res<(Vec<Out>, usize)> {
    let mut styles = BTreeMap::<&str, BTreeMap<u64, Style>>::new();
    for (loc, name) in &seed.placements {
        let (Some(location), Some(style)) = (d.cat.by_name(loc), d.item(name).and_then(Style::of))
        else {
            continue;
        };
        for reference in &location.refs {
            if sizes.contains_key(&reference.hash) || location.kind == "bossheart" {
                for file in &reference.files {
                    styles
                        .entry(file)
                        .or_default()
                        .insert(reference.hash, style);
                }
            }
        }
    }
    let mut outs = Vec::new();
    let mut used = BTreeSet::new();
    let mut count = 0;
    let work = work.to_path_buf();
    for (file, styles) in styles {
        let raw = staging::banc_raw(rf, file, Some(&work))?;
        let mut map = Byml::parse(&raw)?;
        let Some(actors) = map.root.get_mut("Actors").and_then(Node::as_arr_mut) else {
            continue;
        };
        let mut changed = false;
        for actor in actors {
            let Some(style) = hash_of(actor).and_then(|hash| styles.get(&hash)) else {
                continue;
            };
            let Some(target) = actor
                .get("Gyaml")
                .and_then(Node::as_str)
                .and_then(|name| style.target(name))
            else {
                continue;
            };
            actor.set("Gyaml", Node::Str(target.to_string()));
            used.insert(*style);
            changed = true;
            count += 1;
        }
        if changed {
            outs.push(staging::banc_out(rf, file, raw.len(), &map.write()?)?);
        }
    }
    for style in used
        .iter()
        .copied()
        .filter(|style| style.variant().is_some())
    {
        assets(rf, style, &mut outs)?;
    }
    if used.iter().any(|style| style.variant().is_some()) {
        for table in [rows::ACTOR_INFO, rows::GAME_ACTOR_INFO] {
            staging::edit_staged(rf, &mut outs, &work, table, true, |raw| {
                let mut byml = Byml::parse(raw)?;
                let donor = rows::need(&byml, DONOR, table)?.clone();
                for (actor, project) in used.iter().filter_map(|style| style.variant()) {
                    let mut row = donor.clone();
                    row.set(rows::ROW_ID, Node::Str(actor.to_string()));
                    if table == rows::ACTOR_INFO {
                        row.set("ModelProjectName", Node::Str(project.to_string()));
                    } else {
                        row.remove("IsBakeCaster");
                    }
                    rows::insert(&mut byml, row)?;
                }
                byml.write()
            })?;
        }
    }
    Ok((outs, count))
}

fn assets(rf: &mut Romfs, style: Style, outs: &mut Vec<Out>) -> Res<()> {
    let (actor, project) = style.variant().expect("custom chest style");
    let pack = |name| format!("Pack/Actor/{name}.pack.zs");
    let model = |name| format!("Model/{name}.{DONOR}.bfres.zs");
    let texture = |name| format!("Tex/{name}.bntx.zs");
    let albedo = format!("Mt_{actor}_Alb");

    let pack_path = pack(DONOR);
    let mut output = staging::rewrite(rf, &pack_path, |raw| {
        let mut entries = sarc::parse(raw)?;
        let info = format!("Component/ModelInfo/{DONOR}.engine__component__ModelInfo.bgyml");
        let custom_info = info.replace(DONOR, actor);
        let entry = entries
            .iter_mut()
            .find(|entry| entry.name == info)
            .ok_or(Error::Format("chest style: donor has no ModelInfo"))?;
        let mut byml = Byml::parse(&entry.data)?;
        byml.root
            .set("ModelProjectName", Node::Str(project.to_string()));
        entry.name = custom_info.clone();
        entry.data = byml.write()?;

        let root = format!("Actor/{DONOR}.engine__actor__ActorParam.bgyml");
        let entry = entries
            .iter_mut()
            .find(|entry| entry.name == root)
            .ok_or(Error::Format("chest style: donor has no ActorParam"))?;
        let mut byml = Byml::parse(&entry.data)?;
        let components = byml
            .root
            .get_mut("Components")
            .ok_or(Error::Format("chest style: missing actor components"))?;
        components.remove("BancPrimitiveModelComponentRef");
        components.set("ModelInfoRef", Node::Str(format!("?{custom_info}")));
        entry.name = root.replace(DONOR, actor);
        entry.data = byml.write()?;
        sarc::write(&entries)
    })?;
    output.path = pack(actor);
    output.old = 0;
    outs.push(output);

    for (peer, path, is_texture) in [
        (model(DONOR_PROJECT), model(project), false),
        (texture(DONOR_ALBEDO), texture(&albedo), true),
    ] {
        let source = rf.read(&peer)?;
        let mut bytes = rf.zs.decompress(&source)?;
        if is_texture {
            if repaint::repaint(&mut bytes, &|pixel| style.paint(pixel))?.changed == 0 {
                return Err(Error::Format(
                    "chest style: recoloring did not change the albedo",
                ));
            }
        } else if rename(
            &mut bytes,
            &format!("{DONOR_PROJECT}.{DONOR}"),
            &format!("{project}.{DONOR}"),
        )? == 0
        {
            return Err(Error::Format("chest style: missing donor model name"));
        }
        if rename(&mut bytes, DONOR_ALBEDO, &albedo)? == 0 {
            return Err(Error::Format("chest style: missing donor albedo name"));
        }
        outs.push(Out {
            path,
            z: zs::compress_raw(&bytes, zs::dict_of(&source))?,
            old: 0,
            new: bytes.len(),
        });
    }
    Ok(())
}

pub fn size_peer(path: &str) -> Option<String> {
    for style in [Style::Key, Style::Piece, Style::Container, Style::Skull] {
        let (actor, project) = style.variant()?;
        if path == format!("Pack/Actor/{actor}.pack.zs") {
            return Some(format!("Pack/Actor/{DONOR}.pack.zs"));
        }
        if path == format!("Model/{project}.{DONOR}.bfres.zs") {
            return Some(format!("Model/{DONOR_PROJECT}.{DONOR}.bfres.zs"));
        }
        if path == format!("Tex/Mt_{actor}_Alb.bntx.zs") {
            return Some(format!("Tex/{DONOR_ALBEDO}.bntx.zs"));
        }
    }
    None
}

// Keep the donor's packed-file budgeting policy. Some shared entries, including
// the debug menu, have no individual budget in the shipped resource table.
pub fn size_pack_entries(
    table: &mut crate::rsizetable::Rst,
    path: &str,
    peer: &str,
    entries: &[sarc::Entry],
) -> Res<usize> {
    let actor = crate::rsizetable::key(path)
        .trim_start_matches("Pack/Actor/")
        .trim_end_matches(".pack");
    let donor = crate::rsizetable::key(peer)
        .trim_start_matches("Pack/Actor/")
        .trim_end_matches(".pack");
    let mut count = 0;
    for entry in entries {
        if entry.name.contains(actor) {
            let source = entry.name.replace(actor, donor);
            if let Some(size) = table.get(&source) {
                table.set_size(&entry.name, size)?;
                count += 1;
            }
        }
    }
    Ok(count)
}
