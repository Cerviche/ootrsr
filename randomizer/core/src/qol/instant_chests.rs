//! Big-chest flow adapted from Goggles of Truth's quickChest, which credits Mozencaz's
//! OotrR qol_patches.py (MIT). See the source references in NOTICE.

use crate::bfevfl::{Bf, Cont, Event, Flow, Kind, Val};
use crate::error::{Error, Res};
use crate::qol::{Have, edit_zs};
use crate::romfs::Romfs;
use crate::staging::Out;

pub const SETTING: &str = "instant_chests";
const BAD_FLOW: Error = Error::Format("instant chests: unexpected big-chest flow");

fn action_name<'a>(flow: &'a Flow, kind: &Kind) -> Option<&'a str> {
    let Kind::Action { actor, act, .. } = kind else {
        return None;
    };
    flow.actors
        .get(*actor as usize)?
        .actions
        .get(*act as usize)
        .map(String::as_str)
}

fn append(
    flow: &mut Flow,
    name: &str,
    who: &str,
    action: &str,
    next: u16,
    params: Vec<(&str, Val)>,
) -> Res<u16> {
    let (actor, act) = crate::dungeon_credit::action_slot(flow, who, action)?;
    let index = u16::try_from(flow.events.len())
        .ok()
        .filter(|i| *i < u16::MAX)
        .ok_or(BAD_FLOW)?;
    flow.events.push(Event {
        name: name.to_string(),
        kind: Kind::Action {
            actor,
            act,
            next,
            params: Some(Cont {
                items: params
                    .into_iter()
                    .map(|(key, value)| (key.to_string(), value))
                    .collect(),
            }),
        },
    });
    Ok(index)
}

fn patch(raw: &[u8]) -> Res<Vec<u8>> {
    let mut b = Bf::parse(raw)?;
    let f = b
        .flows
        .iter_mut()
        .find(|f| f.name == "Dm_SY_Treasurebox")
        .ok_or(BAD_FLOW)?;
    let root = f
        .entries
        .iter()
        .find(|e| e.name == "Success_")
        .ok_or(BAD_FLOW)?
        .main;
    if !f.entries.iter().any(|e| e.name == "Open") {
        return Err(BAD_FLOW);
    }
    let kind = |index: u16| {
        f.events
            .get(index as usize)
            .map(|e| &e.kind)
            .ok_or(BAD_FLOW)
    };
    let Kind::Switch { cases, .. } = kind(root)? else {
        return Err(BAD_FLOW);
    };
    let fanfare = cases.iter().find(|case| case.val == 0).ok_or(BAD_FLOW)?.ev;
    let Kind::Action {
        next: perform,
        params: Some(params),
        ..
    } = kind(fanfare)?
    else {
        return Err(BAD_FLOW);
    };
    let perform = *perform;
    if action_name(f, kind(fanfare)?) != Some("EventTriggerSoundStartFanfare")
        || !matches!(
            params.get("IsEnableIntro"),
            Some(Val::Bool(1 | 0x8000_0001))
        )
    {
        return Err(BAD_FLOW);
    }
    let Kind::Sub {
        next: wait,
        flow,
        entry,
        ..
    } = kind(perform)?
    else {
        return Err(BAD_FLOW);
    };
    if !flow.is_empty() || entry != "Success_PlayerPerform" {
        return Err(BAD_FLOW);
    }
    let Kind::Action { next: grant, .. } = kind(*wait)? else {
        return Err(BAD_FLOW);
    };
    if action_name(f, kind(*wait)?) != Some("EventWait") {
        return Err(BAD_FLOW);
    }
    let grant = *grant;
    let Kind::Sub {
        next: leave, entry, ..
    } = kind(grant)?
    else {
        return Err(BAD_FLOW);
    };
    if entry != "Success_AddContent" {
        return Err(BAD_FLOW);
    }
    let leave = *leave;
    if !matches!(kind(leave)?, Kind::Sub { entry, .. } if entry == "Success_Leave") {
        return Err(BAD_FLOW);
    }
    let lids: Vec<usize> = f
        .events
        .iter()
        .enumerate()
        .filter_map(|(index, event)| {
            if event.name.starts_with(crate::qol::chest_anim::RING_PREFIX) {
                return None;
            }
            let name = event.kind.params()?.get("ASName")?;
            (action_name(f, &event.kind) == Some("EventPlayAS")
                && matches!(name, Val::Str(s) if s == "FrontOpen" || s == "FrontOpen_Adult"))
            .then_some(index)
        })
        .collect();
    if lids.len() != 2 {
        return Err(BAD_FLOW);
    }
    for index in lids {
        let params = f.events[index].kind.params_mut().ok_or(BAD_FLOW)?;
        let wait = params
            .items
            .iter_mut()
            .find(|(key, _)| key == "IsWaitEnd")
            .ok_or(BAD_FLOW)?;
        wait.1 = Val::Bool(0);
    }
    let params = f.events[fanfare as usize]
        .kind
        .params_mut()
        .ok_or(BAD_FLOW)?;
    let intro = params
        .items
        .iter_mut()
        .find(|(key, _)| key == "IsEnableIntro")
        .ok_or(BAD_FLOW)?;
    intro.1 = Val::Bool(0);

    let hide = append(
        f,
        "OOTRSR_QuickChestHide",
        "Player_Event",
        "EventDeleteShowItem",
        leave,
        vec![
            ("IsWaitEnd", Val::Bool(1)),
            ("IsFadeOut", Val::Bool(0)),
            ("IsScaleOut", Val::Bool(0)),
            ("ChangeVisibleOffWithRequestDelete", Val::Bool(0)),
        ],
    )?;
    let pose_wait = append(
        f,
        "OOTRSR_QuickChestWait",
        "EventSystemActor",
        "EventWait",
        grant,
        vec![("IsWaitEnd", Val::Bool(1)), ("Frames", Val::Int(40))],
    )?;
    let show = append(
        f,
        "OOTRSR_QuickChestShow",
        "Player_Event",
        "EventIgnitionShowItem",
        pose_wait,
        vec![
            ("IsWaitEnd", Val::Bool(1)),
            ("ItemPos", Val::Floats(vec![0.0; 3])),
            ("IsScale", Val::Bool(0)),
            ("CreateTime", Val::Float(0.0)),
            ("IsInvalidateShadow", Val::Bool(1)),
            ("IsAsPlay", Val::Bool(1)),
            ("ASCommand", Val::Str("Rotate_GetDemo".to_string())),
        ],
    )?;
    let pose = append(
        f,
        "OOTRSR_QuickChestPose",
        "Player_Event",
        "EventPlayerPlayASForFlowchart",
        show,
        vec![
            ("UseAnmDriven", Val::Bool(0)),
            ("KeepOneTimeAnm", Val::Bool(0)),
            ("IsWaitEnd", Val::Bool(0)),
            ("ASCommand", Val::Str("DemoGet".to_string())),
            ("IsAllSlot", Val::Bool(1)),
            ("ForceFadeFrame", Val::Float(0.0)),
            ("ClothWarpMode", Val::Int(-1)),
        ],
    )?;
    let create = append(
        f,
        "OOTRSR_QuickChestCreate",
        "Player_Event",
        "EventCreateShowItemFromActorFileName",
        pose,
        vec![
            ("IsWaitEnd", Val::Bool(1)),
            ("Actor", Val::Arg("ContentName".to_string())),
        ],
    )?;
    f.events[perform as usize].kind = Kind::Sub {
        next: create,
        params: None,
        flow: String::new(),
        entry: "Open".to_string(),
    };
    let Kind::Sub { next, .. } = &mut f.events[grant as usize].kind else {
        return Err(BAD_FLOW);
    };
    *next = hide;
    if let Some(problem) = crate::dungeon_credit::sound(f).first() {
        return Err(Error::Msg(format!("instant chests: {problem}")));
    }
    b.write()
}

pub fn stage(rf: &mut Romfs, have: Have) -> Res<Out> {
    edit_zs(rf, have, crate::progressive::BIG_FLOW, patch)
}
