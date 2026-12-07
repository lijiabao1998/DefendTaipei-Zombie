//! The second-wave fictional world, shared by gameplay presentation and saves.
//!
//! This module defines identity and the human factions already present in the
//! executable world. It does not implement infected actors, transmission,
//! diplomacy, or a claim that the outbreak has been eradicated.

use bevy::prelude::*;
use serde::Serialize;

use crate::i18n::Language;

pub const WORLD_ID: &str = "wanhua-outbreak-v1";
pub const WORLD_REVISION: u32 = 1;
pub const SAVE_VERSION: u32 = 2;
pub const SAVE_NAME: &str = "defendtaipei-zombie-outbreak-v2.json";
pub const LEGACY_SAVE_NAME: &str = "defendtaipei-zombie-v1.json";

#[derive(Clone, Copy, Debug, Serialize)]
pub struct LocalizedText {
    pub zh: &'static str,
    pub en: &'static str,
}

impl LocalizedText {
    pub const fn text(self, language: Language) -> &'static str {
        match language {
            Language::ZhTw => self.zh,
            Language::En => self.en,
        }
    }
}

pub const PREMISE: LocalizedText = LocalizedText {
    zh: "原因未明的感染事件封鎖了萬華。照顧同伴、尋找物資，與街坊接通互助路線。",
    en: "An unexplained outbreak has sealed off Wanhua. Care for your companions, find supplies and reconnect the neighbourhood relief routes.",
};

pub const BUILD_SCOPE: LocalizedText = LocalizedText {
    zh: "萬華被封鎖後的生存遊戲。搜刮物資、守住避難所、照顧一起住的人，一區一區接通互助路線。夜裡屍群會撞門，同伴可能被咬；封鎖線上的武裝還守著各個街區。",
    en: "Survival in Wanhua after the cordon. Scavenge, hold your shelter, look after the people who live with you and reconnect the relief routes one area at a time. At night the infected batter the door and companions can be bitten; armed men still hold the cordon in every area.",
};

/// Applied to actual human actors, not a replacement for their existing AI.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Faction {
    MutualAid,
    StreetWatch,
    RiverRelief,
    CordonMilitia,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct FactionDefinition {
    pub id: Faction,
    pub name: LocalizedText,
    pub role: LocalizedText,
    pub hostile_to_player: bool,
    pub human: bool,
}

pub const FACTIONS: &[FactionDefinition] = &[
    FactionDefinition {
        id: Faction::MutualAid,
        name: LocalizedText {
            zh: "萬華互助網",
            en: "Wanhua Mutual Aid",
        },
        role: LocalizedText {
            zh: "留在街區的居民、店家與照護者，共用物資與求助消息。",
            en: "Residents, shopkeepers and carers sharing supplies and calls for help.",
        },
        hostile_to_player: false,
        human: true,
    },
    FactionDefinition {
        id: Faction::StreetWatch,
        name: LocalizedText {
            zh: "街區守望隊",
            en: "Neighbourhood Watch",
        },
        role: LocalizedText {
            zh: "留下守路的志願者與受訓隊員，保護居民並交換補給。",
            en: "Volunteers and trained responders holding local routes and sharing supplies.",
        },
        hostile_to_player: false,
        human: true,
    },
    FactionDefinition {
        id: Faction::RiverRelief,
        name: LocalizedText {
            zh: "沿岸救援隊",
            en: "River Relief",
        },
        role: LocalizedText {
            zh: "沿河集結的救援與航空隊員，提供無線電聯絡、空投、掩護與限時撤離。",
            en: "River-based relief and air crews providing radio contact, supply drops, protective support and a limited evacuation window.",
        },
        hostile_to_player: false,
        human: true,
    },
    FactionDefinition {
        id: Faction::CordonMilitia,
        name: LocalizedText {
            zh: "封鎖武裝",
            en: "Cordon Militia",
        },
        role: LocalizedText {
            zh: "脫離協調的封鎖部隊，挾持倉庫與路口，以武力排斥居民。這些持槍者是人類。",
            en: "Breakaway cordon units occupying stores and junctions and using force against residents. These armed opponents are human.",
        },
        hostile_to_player: true,
        human: true,
    },
];

pub fn faction_definition(faction: Faction) -> &'static FactionDefinition {
    FACTIONS
        .iter()
        .find(|entry| entry.id == faction)
        .expect("complete faction catalogue")
}

pub fn faction_name(faction: Faction, language: Language) -> &'static str {
    faction_definition(faction).name.text(language)
}

/// Adds identity to the real player and hostile human entities. Friendly NPC
/// owners assign their own faction when they spawn their production actors.
pub struct WorldLorePlugin;

impl Plugin for WorldLorePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PostUpdate, tag_human_actors.run_if(crate::boot::done));
    }
}

fn tag_human_actors(
    mut commands: Commands,
    // The infected belong to no faction; only human militia carry one.
    enemies: Query<
        Entity,
        (
            With<crate::combat::Enemy>,
            Without<Faction>,
            Without<crate::outbreak::Infected>,
        ),
    >,
    players: Query<Entity, (With<crate::player::Player>, Without<Faction>)>,
) {
    for entity in &enemies {
        commands.entity(entity).insert(Faction::CordonMilitia);
    }
    for entity in &players {
        commands.entity(entity).insert(Faction::MutualAid);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn current_world_has_explicit_identity_and_human_factions() {
        assert_ne!(SAVE_NAME, LEGACY_SAVE_NAME);
        assert_eq!(
            FACTIONS.iter().map(|f| f.id).collect::<HashSet<_>>().len(),
            4
        );
        assert_eq!(FACTIONS.iter().filter(|f| f.hostile_to_player).count(), 1);
        for faction in FACTIONS {
            assert!(faction.human);
            for language in [Language::ZhTw, Language::En] {
                assert!(!faction.name.text(language).is_empty());
                assert!(!faction.role.text(language).is_empty());
                assert_eq!(
                    faction_name(faction.id, language),
                    faction.name.text(language)
                );
            }
        }
    }
}
