//! The endings a player has reached, kept across runs as the Web keeps them
//! (`defendtaipei-endings-v1`): a save is deleted at death and replaced by a
//! new run, so the record lives in its own small file beside the settings.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::game_flow::{Ending, GameFlow};
use crate::i18n::{Language, tr};
use crate::survival::Shelter;

/// The endings the title lists, in order: `(id, ending)`.
pub(crate) const LISTED: [(&str, Ending); 2] = [
    ("reclaimed", Ending::Reclaimed),
    ("evac_heli", Ending::EvacHelicopter),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Reached {
    /// Times reached.
    pub n: u32,
    /// The earliest day it was reached on.
    pub day: u32,
}

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct EndingsRecord {
    pub reached: BTreeMap<String, Reached>,
}

impl EndingsRecord {
    pub(crate) fn get(&self, ending: Ending) -> Option<Reached> {
        LISTED
            .iter()
            .find(|(_, e)| *e == ending)
            .and_then(|(id, _)| self.reached.get(*id).copied())
    }

    pub(crate) fn count(&self) -> usize {
        LISTED
            .iter()
            .filter(|(id, _)| self.reached.contains_key(*id))
            .count()
    }

    fn note(&mut self, ending: Ending, day: u32) {
        let Some((id, _)) = LISTED.iter().find(|(_, e)| *e == ending) else {
            return;
        };
        let entry = self
            .reached
            .entry((*id).to_owned())
            .or_insert(Reached { n: 0, day });
        entry.n += 1;
        entry.day = entry.day.min(day);
    }
}

/// The name shown once reached.
pub(crate) fn name(ending: Ending, lang: Language) -> &'static str {
    match ending {
        Ending::Reclaimed => tr(lang, "救援走廊恢復", "Relief corridor restored"),
        Ending::EvacHelicopter => tr(lang, "直升機撤離", "Out by helicopter"),
        _ => "",
    }
}

/// What to do to reach it.
pub(crate) fn hint(ending: Ending, lang: Language) -> &'static str {
    match ending {
        Ending::Reclaimed => tr(
            lang,
            "打開萬華十五個街區的封鎖，把互助路線全部接通。",
            "Break the cordon in all fifteen areas of Wanhua and reconnect every relief route.",
        ),
        Ending::EvacHelicopter => tr(
            lang,
            "第 7 天早上到第 8 天傍晚，河濱接應區有直升機。",
            "From the morning of day 7 to the evening of day 8, helicopters wait at the riverside.",
        ),
        _ => "",
    }
}

fn record_path() -> Option<PathBuf> {
    crate::settings::settings_path()
        .and_then(|path| path.parent().map(|dir| dir.join("endings.json")))
}

fn read(path: &Path) -> EndingsRecord {
    fs::read(path)
        .ok()
        .filter(|bytes| bytes.len() <= 65_536)
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn write(path: &Path, record: &EndingsRecord) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("missing endings directory"))?;
    fs::create_dir_all(parent)?;
    let temporary = parent.join(format!(".endings-{}.tmp", std::process::id()));
    fs::write(
        &temporary,
        serde_json::to_vec_pretty(record).map_err(io::Error::other)?,
    )?;
    fs::rename(&temporary, path)
}

fn load(mut commands: Commands) {
    let record = record_path().map(|path| read(&path)).unwrap_or_default();
    commands.insert_resource(record);
}

fn reached(ending: Ending) -> impl FnMut(ResMut<EndingsRecord>, Option<Res<Shelter>>) {
    move |mut record, shelter| {
        let day = shelter.map_or(1, |s| s.day.max(1));
        record.note(ending, day);
        println!(
            "DTENDING reached={ending:?} day={day} count={}",
            record.count()
        );
        if let Some(path) = record_path()
            && let Err(error) = write(&path, &record)
        {
            println!("DTENDING save_error={error}");
        }
    }
}

pub struct EndingsPlugin;

impl Plugin for EndingsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<EndingsRecord>()
            .add_systems(PreStartup, load);
        for (_, ending) in LISTED {
            app.add_systems(OnEnter(GameFlow::GameOver(ending)), reached(ending));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_keeps_the_earliest_day_and_counts_runs() {
        let mut record = EndingsRecord::default();
        record.note(Ending::EvacHelicopter, 8);
        record.note(Ending::EvacHelicopter, 7);
        record.note(Ending::Death, 3);
        assert_eq!(
            record.get(Ending::EvacHelicopter),
            Some(Reached { n: 2, day: 7 })
        );
        assert_eq!(record.get(Ending::Reclaimed), None);
        assert_eq!(record.count(), 1);
        let json = serde_json::to_vec(&record).unwrap();
        let back: EndingsRecord = serde_json::from_slice(&json).unwrap();
        assert_eq!(back, record);
        let old: EndingsRecord = serde_json::from_slice(b"{}").unwrap();
        assert_eq!(old.count(), 0);
    }
}
