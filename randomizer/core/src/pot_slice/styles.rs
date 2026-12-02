//! Reward-specific appearances for the pot and crate actors used by the shuffle.
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::byml::{Byml, Node};
use crate::chest_size::{self, Ctx};
use crate::chest_style::Style as ChestStyle;
use crate::error::{Error, Res};
use crate::pickup_pack::rows;
use crate::placement::hash_of;
use crate::pot_slice::{data::Kind, targets::Give};
use crate::romfs::Romfs;
use crate::rsizetable::{self, Rst};
use crate::slice::data::Data;
use crate::staging::{self, Out};
use crate::{sarc, song_models::rename, tex::repaint};

pub const SETTING: &str = "breakables_match_contents";
const FLYING: &str = "Enemy_FlyingPot";
const FLYING_MODEL: &str = "Component/ModelInfo/Enemy_FlyingPot.engine__component__ModelInfo.bgyml";
const FLYING_ALBEDOS: [&str; 7] = [
    "Rock_Pot_A_Alb",
    "Rock_Pot_A_02_Alb",
    "Rock_Pot_A_03_Alb",
    "Rock_Pot_A_04_Alb",
    "Rock_Pot_A_05_Alb",
    "Rock_Pot_A_06_Alb",
    "Rock_Pot_A_07_Alb",
];

#[derive(Default)]
pub struct Staged {
    pub outputs: Vec<Out>,
    pub count: usize,
    peers: BTreeMap<String, (String, usize, usize)>,
}

impl Staged {
    fn clone_resource(&mut self, mut out: Out, path: String) {
        self.peers
            .insert(path.clone(), (out.path, out.old, out.new));
        out.path = path;
        self.outputs.push(out);
    }

    pub fn grow(&self, rf: &mut Romfs, table: &mut Rst) -> Res<usize> {
        let mut count = 0;
        for (name, (source, old, new)) in &self.peers {
            if let Some(size) = table.get(source) {
                let delta =
                    rsizetable::align(*new as u64).saturating_sub(rsizetable::align(*old as u64));
                let size = u32::try_from(u64::from(size) + delta)
                    .map_err(|_| Error::Format("breakable texture resource size overflow"))?;
                table.set_size(name, size)?;
                count += 1;
            }
        }
        for out in &self.outputs {
            if !self.peers.contains_key(&out.path) {
                count += staging::grow_out(rf, table, out)?;
            }
        }
        Ok(count)
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Finish {
    Key,
    Piece,
    Container,
    Skull,
    Boss,
    Major,
}

const POT_ALBEDO_PREFIX: &str = "Rock_Pot_A_";
const WOOD_CRATE_ATLAS: &str = "Obj_BrokenBox_A_04_Alb";
const IVORY: ([f32; 3], [f32; 3]) = ([136., 120., 91.], [255., 244., 211.]);
const RUBY: ([f32; 3], [f32; 3]) = ([91., 7., 18.], [217., 38., 59.]);
const BRIGHT_RED: ([f32; 3], [f32; 3]) = ([173., 13., 28.], [255., 57., 74.]);
const GOLD: ([f32; 3], [f32; 3]) = ([159., 91., 40.], [255., 211., 147.]);
const CHARCOAL: ([f32; 3], [f32; 3]) = ([9., 11., 15.], [54., 59., 68.]);
const PURPLE: ([f32; 3], [f32; 3]) = ([55., 19., 87.], [154., 85., 211.]);
const BLUE: ([f32; 3], [f32; 3]) = ([9., 24., 63.], [43., 90., 160.]);

impl Finish {
    fn paint(self, [r, g, b]: [u8; 3], accent: bool, mark: bool) -> [u8; 3] {
        let palette = match self {
            Self::Piece | Self::Container if mark => RUBY,
            Self::Piece if accent => RUBY,
            Self::Piece | Self::Container => IVORY,
            Self::Key if accent => BLUE,
            Self::Key => ([87., 96., 112.], [234., 243., 255.]),
            Self::Boss | Self::Major | Self::Skull if accent => GOLD,
            Self::Boss => BLUE,
            Self::Major => ([44., 22., 13.], [129., 84., 47.]),
            Self::Skull => CHARCOAL,
        };
        tint([r, g, b], palette)
    }

    fn pot_color(self, pixel: [u8; 3], trim: bool) -> [u8; 3] {
        match self {
            Self::Skull if trim => tint(pixel, IVORY),
            Self::Major => tint(pixel, if trim { CHARCOAL } else { PURPLE }),
            _ => self.paint(pixel, trim, false),
        }
    }

    fn pot_atlas(self, pixel: [u8; 3], u: f32, v: f32) -> [u8; 3] {
        let shoulder = (0.26..0.40).contains(&v);
        if !matches!(self, Self::Piece | Self::Container) {
            return self.pot_color(pixel, shoulder);
        }

        // The shoulder is visible even when the camera looks down on the pot.
        let x = ((u * 4.0).fract() - 0.5) * 4.8;
        let y = (0.33 - v) * 22.0;
        let mark = heart(x, y, self == Self::Piece);
        let ruby = if self == Self::Container {
            shoulder && !mark
        } else {
            mark || (0.26..0.274).contains(&v) || (0.386..0.40).contains(&v)
        };
        self.paint(pixel, false, ruby)
    }

    fn wooden_crate_color(self, pixel: [u8; 3], crossbeam: bool) -> [u8; 3] {
        let (body, beam) = match self {
            Self::Skull => (CHARCOAL, IVORY),
            Self::Key => (IVORY, BLUE),
            Self::Boss => (BLUE, IVORY),
            Self::Piece => (IVORY, BRIGHT_RED),
            Self::Container => (BRIGHT_RED, IVORY),
            Self::Major => (PURPLE, CHARCOAL),
        };
        tint(pixel, if crossbeam { beam } else { body })
    }

    fn crate_color(self, pixel: [u8; 3]) -> [u8; 3] {
        // Each plank occupies a separate, rotated atlas island. A single
        // finish gives every visible face the same color.
        match self {
            Self::Piece => self.paint(pixel, false, true),
            Self::Major => self.paint(pixel, true, false),
            _ => self.paint(pixel, false, false),
        }
    }
}

fn tint([r, g, b]: [u8; 3], (dark, bright): ([f32; 3], [f32; 3])) -> [u8; 3] {
    let light = (0.30 * f32::from(r) + 0.59 * f32::from(g) + 0.11 * f32::from(b)) / 255.0;
    std::array::from_fn(|i| (dark[i] + light * (bright[i] - dark[i])) as u8)
}

// Full diagonal beam islands, traced on the 512×512 wooden crate atlas.
// The intact crate's numbered texture probe locates the ends omitted from
// the fracture mesh. Shared UVs on other islands keep the body color.
const CROSSBEAM_ISLANDS: &[&[(f32, f32)]] = &[
    &[
        (309., 370.),
        (310., 256.),
        (316., 246.),
        (331., 247.),
        (345., 252.),
        (351., 375.),
        (340., 379.),
        (316., 379.),
    ],
    &[
        (425., 392.),
        (429., 277.),
        (438., 272.),
        (450., 273.),
        (466., 280.),
        (473., 396.),
        (468., 401.),
        (436., 401.),
    ],
];

fn on_crossbeam(u: f32, v: f32) -> bool {
    let (x, y) = (u * 512.0, v * 512.0);
    CROSSBEAM_ISLANDS.iter().any(|polygon| {
        polygon
            .iter()
            .zip(polygon.iter().cycle().skip(1))
            .all(|(&(ax, ay), &(bx, by))| (bx - ax) * (y - ay) - (by - ay) * (x - ax) >= 0.0)
    })
}

fn heart(x: f32, y: f32, quarter: bool) -> bool {
    let shape = |x: f32, y: f32| {
        x.abs() < 1.2 && y.abs() < 1.3 && (x * x + y * y - 1.0).powi(3) - x * x * y.powi(3) <= 0.0
    };
    shape(x, y) && (!quarter || (x < 0.0 && y > 0.0) || !shape(x * 1.16, y * 1.16))
}

fn code(style: Finish) -> char {
    match style {
        Finish::Key => 'K',
        Finish::Piece => 'P',
        Finish::Container => 'H',
        Finish::Skull => 'S',
        Finish::Boss => 'B',
        Finish::Major => 'G',
    }
}

fn value<'a>(node: &'a Node, key: &str) -> Res<&'a str> {
    node.get(key)
        .and_then(Node::as_str)
        .ok_or_else(|| Error::Msg(format!("breakable texture: missing {key}")))
}

fn actor_name(source: &str, style: Finish) -> String {
    if source.starts_with(FLYING) {
        source.replacen(FLYING, &format!("Enemy_Flyin{}Pot", code(style)), 1)
    } else {
        source.replacen("_A_", &format!("_{}_", code(style)), 1)
    }
}

pub fn stage(rf: &mut Romfs, work: &Path, data: &Data, targets: &[Give], ctx: &Ctx) -> Res<Staged> {
    let mut maps = BTreeMap::<&str, BTreeMap<u64, (Kind, Finish)>>::new();
    for target in targets {
        if !matches!(target.kind, Kind::Pot | Kind::Crate | Kind::Flying) {
            continue;
        }
        let Some(item) = data.item(&target.item) else {
            continue;
        };
        let style = match ChestStyle::of(item) {
            Some(ChestStyle::Key) => Some(Finish::Key),
            Some(ChestStyle::Piece) => Some(Finish::Piece),
            Some(ChestStyle::Container) => Some(Finish::Container),
            Some(ChestStyle::Skull) => Some(Finish::Skull),
            Some(ChestStyle::Boss) => Some(Finish::Boss),
            None if item.kind != "SilverRupee"
                && !item.name.starts_with("Bombchus")
                && data
                    .pots
                    .get(&target.name)
                    .is_some_and(|loc| chest_size::major(item, &chest_size::at(loc), ctx)) =>
            {
                Some(Finish::Major)
            }
            None => None,
        };
        if let Some(style) = style {
            for file in &target.files {
                maps.entry(file)
                    .or_default()
                    .insert(target.hash, (target.kind, style));
            }
        }
    }
    let mut staged = Staged::default();
    let mut variants = BTreeSet::new();
    let work = work.to_path_buf();
    for (file, targets) in maps {
        let raw = staging::banc_raw(rf, file, Some(&work))?;
        let mut byml = Byml::parse(&raw)?;
        let actors = byml
            .root
            .get_mut("Actors")
            .and_then(Node::as_arr_mut)
            .ok_or(Error::Format("breakable texture: stage has no actors"))?;
        let before = staged.count;
        for actor in actors {
            let Some((kind, style)) = hash_of(actor).and_then(|hash| targets.get(&hash)).copied()
            else {
                continue;
            };
            let source = value(actor, "Gyaml")?;
            if kind.gyaml(source) {
                variants.insert((source.to_string(), style));
                actor.set("Gyaml", Node::Str(actor_name(source, style)));
                staged.count += 1;
            }
        }
        if staged.count != before {
            staged
                .outputs
                .push(staging::banc_out(rf, file, raw.len(), &byml.write()?)?);
        }
    }
    if variants.is_empty() {
        return Ok(staged);
    }

    let mut rows_to_clone = Vec::new();
    for (source, style) in variants {
        let actor = actor_name(&source, style);
        let (project, fmdb) = stage_variant(rf, &mut staged, &source, &actor, style)?;
        rows_to_clone.push((source, actor, project, fmdb));
    }
    for table in [rows::ACTOR_INFO, rows::GAME_ACTOR_INFO] {
        staging::edit_staged(rf, &mut staged.outputs, &work, table, true, |raw| {
            let mut byml = Byml::parse(raw)?;
            for (source, actor, project, fmdb) in &rows_to_clone {
                let Some(mut row) = rows::find(&byml, source).cloned() else {
                    if table == rows::GAME_ACTOR_INFO {
                        continue;
                    }
                    return Err(Error::Msg(format!(
                        "breakable texture: missing ActorInfo for {source}"
                    )));
                };
                row.set(rows::ROW_ID, Node::Str(actor.clone()));
                if table == rows::ACTOR_INFO {
                    let original = value(&row, "ModelProjectName")?.to_string();
                    row.set("ModelProjectName", Node::Str(project.clone()));
                    row.set("FmdbName", Node::Str(fmdb.clone()));
                    if let Some(resources) =
                        row.get_mut("AnimationResources").and_then(Node::as_arr_mut)
                    {
                        for resource in resources {
                            if resource.get("ModelProjectName").and_then(Node::as_str)
                                == Some(original.as_str())
                            {
                                resource.set("ModelProjectName", Node::Str(project.clone()));
                            }
                        }
                    }
                } else {
                    row.remove("IsBakeCaster");
                }
                rows::insert(&mut byml, row)?;
            }
            byml.write()
        })?;
    }
    Ok(staged)
}

fn stage_variant(
    rf: &mut Romfs,
    staged: &mut Staged,
    source: &str,
    actor: &str,
    style: Finish,
) -> Res<(String, String)> {
    let pack = |name| format!("Pack/Actor/{name}.pack.zs");
    let actor_param = |name| format!("Actor/{name}.engine__actor__ActorParam.bgyml");
    let original = actor_param(source);
    let raw = rf.read_zs(&pack(source))?;
    let mut files = sarc::parse(&raw)?;
    let original_entry = sarc::get(&files, &original)
        .ok_or(Error::Format("breakable texture: missing actor parameters"))?;
    let mut root = Byml::parse(&original_entry.data)?;
    let components = root
        .root
        .get_mut("Components")
        .ok_or(Error::Format("breakable texture: missing actor components"))?;

    let model_path = value(components, "ModelInfoRef")?
        .trim_start_matches('?')
        .to_string();
    let flying = source.starts_with(FLYING);
    let mut model = read_entry(&files, &model_path)?;
    let binding = if flying {
        read_entry(&files, FLYING_MODEL)?
    } else {
        model.clone()
    };
    let old_project = value(&binding.root, "ModelProjectName")?.to_string();
    let model_name = value(&binding.root, "FmdbName")?.to_string();
    let project = if flying {
        format!("Enemy_Flyin{}Pot", code(style))
    } else {
        variant_project(
            &old_project,
            source.as_bytes()[source.len() - 1] as char,
            style,
        )
    };
    if flying {
        let variants = model
            .root
            .get_mut("ModelVariationAnims")
            .and_then(Node::as_arr_mut)
            .ok_or(Error::Format(
                "flying pot texture: missing material animation",
            ))?;
        for variant in variants {
            let new_ref = value(variant, "Fmab")?.replace(
                &format!("/{FLYING}/output/"),
                &format!("/{project}/output/"),
            );
            variant.set("Fmab", Node::Str(new_ref));
        }
    }
    let destruction_path = match components.get("DestructionRef").and_then(Node::as_str) {
        Some(path) => path.trim_start_matches('?').to_string(),
        // The stone crate inherits the standard wooden crate's destruction binding.
        None if source == "Obj_BrokenBox_A_03" => {
            "Destruction/Obj_BrokenBox_A_01.engine__component__DestructionParam.bgyml".to_string()
        }
        None => {
            return Err(Error::Format(
                "breakable texture: missing destruction reference",
            ));
        }
    };
    let destruction = read_entry(&files, &destruction_path)?;
    let fracture_project = value(&destruction.root, "ModelProjectName")?.to_string();
    let fracture_name = value(&destruction.root, "FmdbName")?.to_string();
    // Shared FMDB names let the stock and custom crate resolve to the same
    // loaded model. Give each crate finish its own model and fracture identity.
    let is_crate = source.starts_with("Obj_BrokenBox_");
    let (new_model_name, new_fracture_name) = if is_crate {
        (
            actor_name(&model_name, style),
            actor_name(&fracture_name, style),
        )
    } else {
        (model_name.clone(), fracture_name.clone())
    };

    let new_fracture_project = if flying {
        let id = fracture_name
            .trim_end_matches("_fracture")
            .as_bytes()
            .last()
            .copied()
            .ok_or(Error::Format(
                "flying pot texture: no fracture model number",
            ))?;
        variant_project(&fracture_project, id as char, style)
    } else {
        project.clone()
    };

    for (key, folder, file, suffix, mut params, model_project, model_name) in [
        (
            "ModelInfoRef",
            "Component/ModelInfo",
            model_path,
            "ModelInfo",
            model,
            &project,
            &new_model_name,
        ),
        (
            "DestructionRef",
            "Destruction",
            destruction_path,
            "DestructionParam",
            destruction,
            &new_fracture_project,
            &new_fracture_name,
        ),
    ] {
        let new_file = format!("{folder}/{actor}.engine__component__{suffix}.bgyml");
        params
            .root
            .set("ModelProjectName", Node::Str(model_project.clone()));
        params.root.set("FmdbName", Node::Str(model_name.clone()));
        let bytes = params.write()?;
        let old_len = sarc::get(&files, &file).unwrap().data.len();
        staged
            .peers
            .insert(new_file.clone(), (file, old_len, bytes.len()));
        components.set(key, Node::Str(format!("?{new_file}")));
        sarc::set(&mut files, &new_file, bytes);
    }
    components.remove("BancPrimitiveModelComponentRef");
    let bytes = root.write()?;
    let new_param = actor_param(actor);
    let entry = files
        .iter_mut()
        .find(|entry| entry.name == original)
        .unwrap();
    staged
        .peers
        .insert(new_param.clone(), (original, entry.data.len(), bytes.len()));
    entry.name = new_param;
    entry.data = bytes;
    let out = staging::rewrite(rf, &pack(source), |_| sarc::write(&files))?;
    staged.clone_resource(out, pack(actor));

    for (source_project, target_project, fmdb, new_fmdb) in [
        (&old_project, &project, &model_name, &new_model_name),
        (
            &fracture_project,
            &new_fracture_project,
            &fracture_name,
            &new_fracture_name,
        ),
    ] {
        let old_resource = format!("{source_project}.{fmdb}");
        let resource = format!("{target_project}.{new_fmdb}");
        let path = format!("Model/{resource}.bfres.zs");
        if staged.peers.contains_key(&path) {
            continue;
        }
        let albedo = albedo_of(fmdb)?;
        let new_albedo = stage_texture(rf, staged, &albedo, style)?;
        let out = staging::rewrite(rf, &format!("Model/{old_resource}.bfres.zs"), |raw| {
            let mut bytes = raw.to_vec();
            checked_rename(&mut bytes, &old_resource, &resource)?;
            if fmdb != new_fmdb {
                let length = char::from(
                    u8::try_from(fmdb.len())
                        .map_err(|_| Error::Format("breakable model name too long"))?,
                );
                checked_rename(
                    &mut bytes,
                    &format!("{length}\0{fmdb}\0"),
                    &format!("{length}\0{new_fmdb}\0"),
                )?;
            }
            checked_rename(&mut bytes, &albedo, &new_albedo)?;
            Ok(bytes)
        })?;
        staged.clone_resource(out, path);
    }

    let stock_animation = format!("{old_project}.anim");
    let stock_file = format!("Model/{stock_animation}.bfres.zs");
    let animation = format!("{project}.anim");
    let animation_file = format!("Model/{animation}.bfres.zs");
    if !staged.peers.contains_key(&animation_file) && rf.has(&stock_file)? {
        let mut albedos = Vec::new();
        if flying {
            // The flying-pot material animation replaces the model's albedo as it
            // selects the original dungeon palette, so style those bindings too.
            for source in FLYING_ALBEDOS {
                albedos.push((source, stage_texture(rf, staged, source, style)?));
            }
        }
        let out = staging::rewrite(rf, &stock_file, |raw| {
            let mut bytes = raw.to_vec();
            checked_rename(&mut bytes, &stock_animation, &animation)?;
            for (source, target) in &albedos {
                checked_rename(&mut bytes, source, target)?;
            }
            Ok(bytes)
        })?;
        staged.clone_resource(out, animation_file);
    }
    Ok((project, new_model_name))
}

fn variant_project(source: &str, id: char, style: Finish) -> String {
    format!("{}{}{id}", &source[..source.len() - 2], code(style))
}

fn stage_texture(rf: &mut Romfs, staged: &mut Staged, albedo: &str, style: Finish) -> Res<String> {
    let name = albedo.replacen("_A_", &format!("_{}_", code(style)), 1);
    let path = format!("Tex/{name}.bntx.zs");
    if !staged.peers.contains_key(&path) {
        let out = staging::rewrite(rf, &format!("Tex/{albedo}.bntx.zs"), |raw| {
            let mut bytes = raw.to_vec();
            let recolored = if albedo.starts_with(POT_ALBEDO_PREFIX) {
                repaint::atlas(&mut bytes, |pixel, u, v| style.pot_atlas(pixel, u, v))?
            } else if albedo == WOOD_CRATE_ATLAS {
                repaint::atlas(&mut bytes, |pixel, u, v| {
                    style.wooden_crate_color(pixel, on_crossbeam(u, v))
                })?
            } else {
                repaint::repaint(&mut bytes, &|pixel| style.crate_color(pixel))?
            };
            if recolored.changed == 0 {
                return Err(Error::Format(
                    "breakable texture: recoloring did not change the albedo",
                ));
            }
            checked_rename(&mut bytes, albedo, &name)?;
            Ok(bytes)
        })?;
        staged.clone_resource(out, path);
    }
    Ok(name)
}

fn read_entry(files: &[sarc::Entry], path: &str) -> Res<Byml> {
    let entry = sarc::get(files, path)
        .ok_or_else(|| Error::Msg(format!("breakable texture: missing packed file {path}")))?;
    Byml::parse(&entry.data)
}

fn checked_rename(bytes: &mut [u8], source: &str, target: &str) -> Res<()> {
    if rename(bytes, source, target)? == 0 {
        return Err(Error::Msg(format!(
            "breakable texture: missing asset name {source}"
        )));
    }
    Ok(())
}

fn albedo_of(fmdb: &str) -> Res<String> {
    match fmdb {
        "Enemy_FlyingPot" | "Obj_Pot_A_01" | "Obj_Pot_A_fracture" => {
            Ok("Rock_Pot_A_Alb".to_string())
        }
        "Obj_BrokenBox_A_03" => Ok("Stone_BrokenBox_A_Alb".to_string()),
        "Obj_BrokenBox_A_04" | "Obj_BrokenBox_A_04_fracture" => {
            Ok("Obj_BrokenBox_A_04_Alb".to_string())
        }
        _ => fmdb
            .strip_prefix("Obj_Pot_A_")
            .map(|id| format!("Rock_Pot_A_{}_Alb", id.trim_end_matches("_fracture")))
            .ok_or_else(|| Error::Msg(format!("breakable texture: unsupported model {fmdb}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_breakable_styles_can_be_built_from_111() {
        let Some(root) = std::env::var_os("OOTRSR_TEST_ROMFS") else {
            return;
        };
        let mut rf = Romfs::open(Path::new(&root)).unwrap();
        let mut table = rsizetable::load(&mut rf).unwrap();
        for style in [
            Finish::Key,
            Finish::Piece,
            Finish::Container,
            Finish::Skull,
            Finish::Boss,
            Finish::Major,
        ] {
            let mut staged = Staged::default();
            let sources = [
                "Obj_Pot_A_01",
                "Obj_Pot_A_02",
                "Obj_Pot_A_03",
                "Obj_Pot_A_04",
                "Obj_Pot_A_05",
                "Obj_Pot_A_06",
                "Obj_Pot_A_07",
                "Obj_Pot_A_08",
                "Obj_BrokenBox_A_01",
                "Obj_BrokenBox_A_03",
                "Enemy_FlyingPot_IceCavern",
                "Enemy_FlyingPot_ShadowTemple",
                "Enemy_FlyingPot_SpiritTemple",
            ];
            for source in sources {
                let actor = actor_name(source, style);
                stage_variant(&mut rf, &mut staged, source, &actor, style)
                    .unwrap_or_else(|err| panic!("{source} {style:?}: {err}"));
            }
            staged.grow(&mut rf, &mut table).unwrap();
            for out in &staged.outputs {
                assert!(table.get(&out.path).is_some(), "{}", out.path);
            }
        }
    }
}
