//! Wave 2 fiction: an infection disaster in Wanhua of unknown cause and date.
//! Stable legacy event IDs and mechanical times are retained. Armed opponents
//! are human Cordon Militia; zombie behaviour and infection mechanics belong to
//! Wave 3. The catalog supplies localized copy, not an additional scheduler.

use bevy::prelude::*;

use crate::i18n::{Language, tr};

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoryEmit {
    Broadcast(&'static str),
    AlertTest,
    Alert,
    AlertClear,
}

#[allow(dead_code)]
pub struct StoryEvent {
    pub id: &'static str,
    pub act: u8,
    pub text: &'static str,
    pub text_en: &'static str,
    pub ending: bool,
    pub emits: &'static [StoryEmit],
}

pub struct RadioScript {
    pub id: &'static str,
    pub text: &'static str,
    pub text_en: &'static str,
}

impl StoryEvent {
    pub fn body(&self, lang: Language) -> &'static str {
        tr(lang, self.text, self.text_en)
    }
}

impl RadioScript {
    pub fn body(&self, lang: Language) -> &'static str {
        tr(lang, self.text, self.text_en)
    }
}

pub const AM765_STATION: &str = "萬華互助網 AM765";

pub fn radio_station(lang: Language) -> &'static str {
    tr(lang, AM765_STATION, "Wanhua Mutual Aid AM765")
}

pub const AM765: &[RadioScript] = &[
    RadioScript {
        id: "am765_drill_01",
        text: "這裡是萬華互助網 AM765。多處傳出原因不明的感染事件，起因與最早發生時間仍未確認。請協助鄰居尋找避難處，別把未經查證的消息當成事實。",
        text_en: "Wanhua Mutual Aid AM765. Reports of an unexplained infection are coming from several locations. Its cause and starting date remain unknown. Help neighbours find shelter and distinguish confirmed reports from rumours.",
    },
    RadioScript {
        id: "am765_all_clear",
        text: "萬華互助網通報：十五個街區的封鎖哨點已清除，救援走廊重新接通。解除的是路線警報，感染危機仍未結束；請繼續照顧留在城裡的人。",
        text_en: "Wanhua Mutual Aid: militia checkpoints in all fifteen districts are cleared and the relief corridor is connected again. This all-clear applies to the route, not the infection disaster. Those still in the city need your help.",
    },
];

/// Stable seconds into the opening; the save validator also uses this length.
pub const PRO_NEWS: &[(f32, &str, &str)] = &[
    (
        3.0,
        "街坊通訊",
        "萬華的早晨。鄰居傳來一張求助清單：飲水、繃帶、能過夜的地方。",
    ),
    (
        12.0,
        "緊急消息",
        "多處出現不明感染事件；病因與最早發生日期都還無法確認。請勿轉傳來源不明的消息。",
    ),
    (
        24.0,
        "交通通報",
        "西門町周邊開始封路。街區守望隊正在替居民確認可通行的巷弄。",
    ),
    (
        38.0,
        "萬華互助網",
        "通訊斷斷續續。先確認家人在哪裡，準備物資，向附近的避難所報平安。",
    ),
];

const PRO_NEWS_EN: &[(&str, &str)] = &[
    (
        "Neighbourhood messages",
        "Morning in Wanhua. A neighbour shares a list of needs: drinking water, bandages and somewhere to sleep.",
    ),
    (
        "Urgent report",
        "Unexplained infections have been reported in several places. Neither the cause nor the starting date is confirmed. Do not pass rumours off as facts.",
    ),
    (
        "Travel notice",
        "Roads around Ximending are being blocked. Neighbourhood Watch is checking which alleys residents can still use.",
    ),
    (
        "Wanhua Mutual Aid",
        "Connections keep dropping. Find out where your family is, gather supplies and let a nearby shelter know you are safe.",
    ),
];

pub fn prologue_news(index: usize, lang: Language) -> Option<(f32, &'static str, &'static str)> {
    let &(second, who, text) = PRO_NEWS.get(index)?;
    Some(match lang {
        Language::ZhTw => (second, who, text),
        Language::En => {
            let &(who, text) = PRO_NEWS_EN.get(index)?;
            (second, who, text)
        }
    })
}

const ACT1: &[StoryEvent] = &[
    StoryEvent {
        id: "act1_drill_news",
        act: 1,
        text: "收音機傳來消息：萬華多處出現不明感染，互助網正在核對求助地點。",
        text_en: "The radio reports unexplained infections across Wanhua. Mutual Aid volunteers are checking calls for help.",
        ending: false,
        emits: &[StoryEmit::Broadcast("am765_drill_01")],
    },
    StoryEvent {
        id: "act1_panic_buying",
        act: 1,
        text: "萬華的超市門口排起長龍，泡麵和瓶裝水的貨架空了一半。街坊開始登記獨居者的需要。",
        text_en: "Queues form outside Wanhua supermarkets and shelves of noodles and water are half empty. Neighbours begin listing the needs of people living alone.",
        ending: false,
        emits: &[],
    },
    StoryEvent {
        id: "act1_siren_test",
        act: 1,
        text: "里辦公室測試緊急廣播，請居民互相確認最近的避難處。",
        text_en: "The neighbourhood office tests its emergency broadcast and asks residents to check where their nearest shelter is.",
        ending: false,
        emits: &[StoryEmit::AlertTest],
    },
];

pub const ALL_CLEAR_ID: &str = "ending_all_clear";

const ACT4: &[StoryEvent] = &[StoryEvent {
    id: ALL_CLEAR_ID,
    act: 4,
    text: "救援走廊已恢復。街區守望隊守住交接點，萬華互助網重新送出補給；感染危機仍在，這只是大家繼續活下去的起點。",
    text_en: "The relief corridor is restored. Neighbourhood Watch holds the transfer points and Wanhua Mutual Aid can move supplies again. The infection disaster remains; this is a way to keep going, not its end.",
    ending: true,
    emits: &[
        StoryEmit::AlertClear,
        StoryEmit::Broadcast("am765_all_clear"),
    ],
}];

#[allow(dead_code)]
pub const STORY_ACTS: &[(u8, &str)] = &[(1, "異常通報"), (2, "封鎖"), (3, "互助"), (4, "救援走廊")];

pub fn story_events() -> impl Iterator<Item = &'static StoryEvent> {
    ACT1.iter().chain(ACT4.iter())
}

pub fn event_by_id(id: &str) -> Option<&'static StoryEvent> {
    story_events().find(|event| event.id == id)
}

pub fn script_by_id(id: &str) -> Option<&'static RadioScript> {
    AM765.iter().find(|script| script.id == id)
}

/// The fifteen relief-corridor areas. Clearing their human militia checkpoints
/// does not establish that infection has ended; outer districts are not counted.
pub const WANHUA_DISTRICTS: &[&str] = &[
    "西門町",
    "中華路",
    "康定路",
    "龍山寺",
    "貴陽街",
    "華西街",
    "西園路",
    "華江",
    "東園",
    "萬大路",
    "南機場",
    "青年公園",
    "加蚋仔",
    "馬場町",
    "雙園",
];

/// UI or debug asks the runner to fire one catalog id. A repeat does nothing.
#[derive(Message, Clone, Debug)]
pub struct RunStoryEvent {
    pub id: String,
}

/// `alert` bus: test chime, emergency siren, or route all-clear.
#[allow(dead_code)]
#[derive(Message, Clone, Copy, Debug)]
pub struct StoryAlert {
    pub kind: AlertKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlertKind {
    Test,
    Alert,
    Clear,
}

/// A localized radio line started. Audio plays its bed; UI can show `text`.
#[allow(dead_code)]
#[derive(Message, Clone, Copy, Debug)]
pub struct StoryBroadcast {
    pub id: &'static str,
    pub station: &'static str,
    pub text: &'static str,
}

/// Map reports one of [`WANHUA_DISTRICTS`] taken back.
#[derive(Message, Clone, Debug)]
pub struct DistrictReclaimed {
    pub name: String,
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EvacRoute {
    Helicopter,
    Boat,
}

/// Extraction completed. Only the helicopter route is currently playable;
/// Boat retains its legacy identifier but is not advertised as an available route.
#[derive(Message, Clone, Copy, Debug)]
pub struct EvacComplete {
    pub route: EvacRoute,
}

/// Localized lore on the inherited `STORY` clock, in minutes from day 1 at 00:00.
pub struct TimelineLine {
    pub minute: u32,
    pub id: &'static str,
    pub who: &'static str,
    pub who_en: &'static str,
    pub text: &'static str,
    pub text_en: &'static str,
    /// `who` starts with 📻 in the original, so it also plays the radio bed.
    pub radio: bool,
}

impl TimelineLine {
    pub fn speaker(&self, lang: Language) -> &'static str {
        tr(lang, self.who, self.who_en)
    }
    pub fn body(&self, lang: Language) -> &'static str {
        tr(lang, self.text, self.text_en)
    }
}

/// The opening still sets the mechanical clock to 07:20, without an absolute date.
pub const PROLOGUE_START_MIN: f32 = 7.0 * 60.0 + 20.0;

/// Original default: one real hour per in-game day; the chosen day length divides this rate.
pub const GAME_MINUTES_PER_REAL_SECOND: f32 = 1440.0 / 3600.0;

/// 第3天 19:00 斷電・第5天 07:00 斷水. Day 7 06:00 through day 8 18:00 is the evac window.
pub const POWER_OFF: u32 = 2 * 1440 + 19 * 60;
pub const WATER_OFF: u32 = 4 * 1440 + 7 * 60;
pub const EVAC_OPEN: u32 = 6 * 1440 + 6 * 60;
pub const EVAC_CLOSE: u32 = 7 * 1440 + 18 * 60;

pub const TIMELINE: &[TimelineLine] = &[
    TimelineLine {
        minute: 8 * 60 + 5,
        id: "a",
        who: "緊急通報",
        who_en: "Emergency notice",
        text: "封鎖武裝已占據萬華幾處路口，宣布二十時後禁止通行。這些人類武裝人員正扣留物資；避開他們的哨點，先找到避難處。",
        text_en: "Cordon Militia has seized several junctions and announced a curfew after 20:00. These human armed groups are holding supplies. Avoid their checkpoints and find shelter.",
        radio: false,
    },
    TimelineLine {
        minute: 12 * 60,
        id: "b",
        who: "萬華互助網 AM765",
        who_en: "Wanhua Mutual Aid AM765",
        text: "封鎖武裝聲稱供應正常，但維修人員已無法進入部分變電所。請先儲水與充電，不要把物資交給來源不明的收繳隊。",
        text_en: "Cordon Militia claims services are normal, but repair crews cannot reach some substations. Store water and charge your equipment. Do not surrender supplies to unidentified collection squads.",
        radio: true,
    },
    TimelineLine {
        minute: 1440 + 7 * 60,
        id: "r1",
        who: "街區守望隊無線電",
        who_en: "Neighbourhood Watch radio",
        text: "我們守的是街坊的交接點，不是哪一方的領土。萬華互助網需要大家回報可走的路；遇到封鎖武裝，先保住自己。",
        text_en: "We hold transfer points for our neighbours, not territory for a state. Wanhua Mutual Aid needs reports of passable streets. If you encounter Cordon Militia, keep yourself alive first.",
        radio: true,
    },
    TimelineLine {
        minute: 1440 + 9 * 60,
        id: "c",
        who: "萬華互助網・街坊群組",
        who_en: "Wanhua Mutual Aid · neighbours",
        text: "維修人員被擋在封鎖線外，請幫獨居鄰居裝滿水桶，將還能使用的充電點告訴大家。",
        text_en: "Repair crews are trapped outside the cordon. Help neighbours living alone fill their water containers and share the locations of working charging points.",
        radio: false,
    },
    TimelineLine {
        minute: 2 * 1440 + 14 * 60,
        id: "d",
        who: "設施維修通報",
        who_en: "Utility maintenance notice",
        text: "變電設備無法維修，預計今晚十九時停止供電。請把容易壞的食物先用掉，留下照明與收音機的電池。",
        text_en: "Substation repairs are blocked. Power is expected to fail at 19:00 tonight. Use perishable food first and keep batteries for lights and radios.",
        radio: false,
    },
    TimelineLine {
        minute: POWER_OFF,
        id: "P",
        who: "停電",
        who_en: "Blackout",
        text: "整條街一瞬間暗了下來。冰箱停了，裡面的食物撐不了多久。",
        text_en: "The street goes dark at once. Refrigerators have stopped; the food inside will not keep for long.",
        radio: false,
    },
    TimelineLine {
        minute: 2 * 1440 + 21 * 60,
        id: "r2",
        who: "萬華互助網 AM765",
        who_en: "Wanhua Mutual Aid AM765",
        text: "電池收音機仍能收訊。封鎖武裝的夜巡會用手電筒搜索，他們是會開槍的人類；看到光束，先避進騎樓或室內。",
        text_en: "Battery radios can still receive us. Cordon Militia night patrols search with flashlights. They are humans with firearms; get under an arcade or indoors when you see their beams.",
        radio: true,
    },
    TimelineLine {
        minute: 3 * 1440 + 10 * 60,
        id: "e",
        who: "設施維修通報",
        who_en: "Utility maintenance notice",
        text: "加壓站停擺，供水正在減少。請先補足飲水，留意明早的停水通知，互助網會登記缺水的住戶。",
        text_en: "Pumping stations are failing and water supplies are dwindling. Fill drinking-water containers and listen for tomorrow morning's cutoff notice. Mutual Aid is recording households in need.",
        radio: true,
    },
    TimelineLine {
        minute: 3 * 1440 + 13 * 60,
        id: "r3",
        who: "沿岸救援隊無線電",
        who_en: "River Relief radio",
        text: "十五時前後有一批物資會落到萬華，紅色煙霧標示落點。封鎖武裝也會搶補給，拿到物資後別在現場停留。",
        text_en: "A supply drop is due in Wanhua around 15:00. Red smoke marks the landing point. Cordon Militia also seizes supplies; collect what you can and move away.",
        radio: true,
    },
    TimelineLine {
        minute: 3 * 1440 + 15 * 60,
        id: "AD",
        who: "補給空投",
        who_en: "Supply drop",
        text: "遠處升起一道紅色煙霧。沿岸救援隊的補給已落地，封鎖武裝的巡邏也可能往那裡移動。",
        text_en: "Red smoke rises in the distance. River Relief supplies have landed, and Cordon Militia patrols may be heading there too.",
        radio: false,
    },
    TimelineLine {
        minute: WATER_OFF,
        id: "W",
        who: "停水",
        who_en: "Water cutoff",
        text: "水龍頭只流出幾滴黃水就停了。從現在起，每一瓶水都很珍貴。",
        text_en: "A few drops of yellow water trickle from the tap, then it stops. Every bottle now matters.",
        radio: false,
    },
    TimelineLine {
        minute: 4 * 1440 + 20 * 60,
        id: "r4",
        who: "萬華互助網 AM765",
        who_en: "Wanhua Mutual Aid AM765",
        text: "缺水住戶請向附近守望據點登記。能接雨水的屋頂也請回報，互助網會把消息傳到避難所。",
        text_en: "Households without water should register at a nearby Watch post. Report roofs that can collect rainwater; Mutual Aid will relay the information to shelters.",
        radio: true,
    },
    TimelineLine {
        minute: 5 * 1440 + 20 * 60,
        id: "e0",
        who: "沿岸救援隊無線電",
        who_en: "River Relief radio",
        text: "西側河濱正在準備直升機接應點。明早六時起有一段有限的撤離窗口；請收聽確認，沒有開放水路接應。",
        text_en: "A helicopter landing zone is being prepared by the western riverside. A limited extraction window begins at 06:00 tomorrow. Listen for confirmation; no boat extraction is operating.",
        radio: true,
    },
    TimelineLine {
        minute: EVAC_OPEN,
        id: "e1",
        who: "沿岸救援隊無線電",
        who_en: "River Relief radio",
        text: "直升機撤離窗口開啟。前往西側河濱綠色 H 與紅色信號彈處，窗口到第八天十八時截止。留下來的人，請繼續協助接通補給路線。",
        text_en: "The helicopter extraction window is open. Find the green H and red flare by the western riverside before 18:00 on day 8. If you stay, help reconnect the relief routes.",
        radio: true,
    },
    TimelineLine {
        minute: 6 * 1440 + 12 * 60,
        id: "r5",
        who: "萬華互助網 AM765",
        who_en: "Wanhua Mutual Aid AM765",
        text: "每清掉一處封鎖武裝哨點，就能多接通一段送水送糧的路。路線是否開通，請以實際街區通報為準；感染危機尚未解除。",
        text_en: "Each cleared Cordon Militia checkpoint reconnects another route for water and food. Consult actual district reports for which routes are open. The infection disaster has not ended.",
        radio: true,
    },
    TimelineLine {
        minute: EVAC_CLOSE,
        id: "e2",
        who: "沿岸救援隊無線電",
        who_en: "River Relief radio",
        text: "這一輪直升機撤離已結束。萬華互助網與街區守望隊仍在接通街區，留下來的人請向避難所報平安。",
        text_en: "This helicopter extraction window has closed. Wanhua Mutual Aid and Neighbourhood Watch are still reconnecting the districts. If you remain, check in with a shelter.",
        radio: true,
    },
];

pub fn evac_open(game_min: f32, already: bool) -> bool {
    !already && game_min >= EVAC_OPEN as f32 && game_min < EVAC_CLOSE as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wave_two_catalog_keeps_ids_times_and_complete_localized_copy() {
        // Independent snapshot of inherited mechanical scheduling. Rewriting
        // lore must not advance utility failures or extraction deadlines.
        let expected = [
            ("a", 485, false),
            ("b", 720, true),
            ("r1", 1860, true),
            ("c", 1980, false),
            ("d", 3720, false),
            ("P", 4020, false),
            ("r2", 4140, true),
            ("e", 4920, true),
            ("r3", 5100, true),
            ("AD", 5220, false),
            ("W", 6180, false),
            ("r4", 6960, true),
            ("e0", 8400, true),
            ("e1", 9000, true),
            ("r5", 9360, true),
            ("e2", 11160, true),
        ];
        assert_eq!(TIMELINE.len(), expected.len());
        let mut ids = std::collections::HashSet::new();
        for (line, (id, minute, radio)) in TIMELINE.iter().zip(expected) {
            assert_eq!((line.id, line.minute, line.radio), (id, minute, radio));
            assert!(ids.insert(line.id));
            for lang in [Language::ZhTw, Language::En] {
                assert!(!line.speaker(lang).is_empty());
                assert!(!line.body(lang).is_empty());
            }
            assert_ne!(line.body(Language::ZhTw), line.body(Language::En));
        }
        assert_eq!(PRO_NEWS.len(), PRO_NEWS_EN.len());
        for (index, second) in [3.0, 12.0, 24.0, 38.0].into_iter().enumerate() {
            for lang in [Language::ZhTw, Language::En] {
                let (time, who, body) = prologue_news(index, lang).unwrap();
                assert_eq!(time, second);
                assert!(!who.is_empty() && !body.is_empty());
            }
        }
        assert!(prologue_news(PRO_NEWS.len(), Language::En).is_none());
        for event in story_events() {
            assert!(ids.insert(event.id));
            for lang in [Language::ZhTw, Language::En] {
                assert!(!event.body(lang).is_empty());
            }
            for emit in event.emits {
                if let StoryEmit::Broadcast(id) = emit {
                    let script = script_by_id(id).expect("catalog broadcast must resolve");
                    for lang in [Language::ZhTw, Language::En] {
                        assert!(!script.body(lang).is_empty());
                    }
                }
            }
        }
    }

    #[test]
    fn timeline_matches_the_original_clock() {
        assert_eq!(PROLOGUE_START_MIN, 440.0);
        assert_eq!(POWER_OFF, 2 * 1440 + 19 * 60);
        assert_eq!(WATER_OFF, 4 * 1440 + 7 * 60);
        assert_eq!(EVAC_OPEN, 6 * 1440 + 6 * 60);
        assert_eq!(EVAC_CLOSE, 7 * 1440 + 18 * 60);
        let open = TIMELINE.iter().find(|line| line.id == "e1").unwrap();
        let shut = TIMELINE.iter().find(|line| line.id == "e2").unwrap();
        assert_eq!(open.minute, EVAC_OPEN);
        assert_eq!(shut.minute, EVAC_CLOSE);
        assert!(open.radio && shut.radio);
        assert!(TIMELINE.iter().any(|line| line.id == "b" && line.radio));
        assert!(TIMELINE.iter().any(|line| line.id == "P" && !line.radio));
        assert!(evac_open(EVAC_OPEN as f32, false));
        assert!(!evac_open(EVAC_CLOSE as f32, false));
        assert!(!evac_open(EVAC_OPEN as f32 + 10.0, true));
    }
}
