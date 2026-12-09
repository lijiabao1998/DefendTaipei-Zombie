//! Playable survivors, ported from `src/player/roles.ts`.
//! Looks are the original outfit colors. This crate does not spawn character models.

use bevy::prelude::*;

use crate::i18n::{Language, tr};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Gender {
    #[default]
    Male,
    Female,
}

impl Gender {
    pub fn label(self, lang: Language) -> &'static str {
        match self {
            Self::Male => tr(lang, "男", "Male"),
            Self::Female => tr(lang, "女", "Female"),
        }
    }

    fn index(self) -> usize {
        match self {
            Self::Male => 0,
            Self::Female => 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spawn {
    Home,
    Hospital,
    Scooter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dest {
    School,
    Office,
    Hospital,
    Delivery,
    Site,
}

#[derive(Clone, Copy, Debug)]
pub struct Skills {
    pub medic: u8,
    pub repair: u8,
    pub lockpick: bool,
    pub ride: f32,
    pub streets: bool,
    pub carry: f32,
    pub rest: f32,
    pub stealth: u8,
    pub marksmanship: f32,
    pub melee: f32,
    pub scavenge: u8,
    pub barter: u8,
    pub sprint: f32,
    pub fortify: u8,
    pub armor_res: u8,
    pub radio_boost: u8,
    pub iron_will: u8,
}

impl Skills {
    const fn new() -> Self {
        Self {
            medic: 0,
            repair: 0,
            lockpick: false,
            ride: 0.0,
            streets: false,
            carry: 1.0,
            rest: 1.0,
            stealth: 0,
            marksmanship: 1.0,
            melee: 1.0,
            scavenge: 0,
            barter: 0,
            sprint: 1.0,
            fortify: 0,
            armor_res: 0,
            radio_boost: 0,
            iron_will: 0,
        }
    }

    pub fn summary(self, lang: Language) -> String {
        let mut parts: Vec<String> = Vec::new();
        let zh = lang == Language::ZhTw;
        if self.medic > 0 {
            parts.push(if zh {
                format!("醫療 Lv{}", self.medic)
            } else {
                format!("Medic Lv{}", self.medic)
            });
        }
        if self.repair > 0 {
            parts.push(if zh {
                format!("修繕 Lv{}", self.repair)
            } else {
                format!("Repair Lv{}", self.repair)
            });
        }
        if self.lockpick {
            parts.push(tr(lang, "開鎖", "Lockpick").into());
        }
        if self.ride > 1.01 {
            let pct = ((self.ride - 1.0) * 100.0).round() as i32;
            parts.push(if zh {
                format!("騎行 +{pct}%")
            } else {
                format!("Ride +{pct}%")
            });
        }
        if self.streets {
            parts.push(tr(lang, "熟路", "Streetwise").into());
        }
        if (self.carry - 1.0).abs() >= 0.04 {
            let pct = ((self.carry - 1.0) * 100.0).round() as i32;
            parts.push(if zh {
                format!("負重 {pct:+}%")
            } else {
                format!("Carry {pct:+}%")
            });
        }
        if self.rest > 1.04 {
            let pct = ((self.rest - 1.0) * 100.0).round() as i32;
            parts.push(if zh {
                format!("休養 +{pct}%")
            } else {
                format!("Rest +{pct}%")
            });
        }
        if self.stealth > 0 {
            parts.push(if zh {
                format!("潛行 Lv{}", self.stealth)
            } else {
                format!("Stealth Lv{}", self.stealth)
            });
        }
        if self.marksmanship > 1.01 {
            let pct = ((self.marksmanship - 1.0) * 100.0).round() as i32;
            parts.push(if zh {
                format!("射擊 +{pct}%")
            } else {
                format!("Aim +{pct}%")
            });
        }
        if self.melee > 1.01 {
            let pct = ((self.melee - 1.0) * 100.0).round() as i32;
            parts.push(if zh {
                format!("近戰 +{pct}%")
            } else {
                format!("Melee +{pct}%")
            });
        }
        if self.scavenge > 0 {
            parts.push(if zh {
                format!("搜刮 Lv{}", self.scavenge)
            } else {
                format!("Scavenge Lv{}", self.scavenge)
            });
        }
        if self.barter > 0 {
            parts.push(if zh {
                format!("議價 Lv{}", self.barter)
            } else {
                format!("Barter Lv{}", self.barter)
            });
        }
        if self.sprint > 1.01 {
            let pct = ((self.sprint - 1.0) * 100.0).round() as i32;
            parts.push(if zh {
                format!("衝刺 +{pct}%")
            } else {
                format!("Sprint +{pct}%")
            });
        }
        if self.fortify > 0 {
            parts.push(if zh {
                format!("防禦 Lv{}", self.fortify)
            } else {
                format!("Fortify Lv{}", self.fortify)
            });
        }
        if self.armor_res > 0 {
            parts.push(if zh {
                format!("抗傷 Lv{}", self.armor_res)
            } else {
                format!("Armor Lv{}", self.armor_res)
            });
        }
        if self.radio_boost > 0 {
            parts.push(if zh {
                format!("偵察 Lv{}", self.radio_boost)
            } else {
                format!("Recon Lv{}", self.radio_boost)
            });
        }
        if self.iron_will > 0 {
            parts.push(if zh {
                format!("毅力 Lv{}", self.iron_will)
            } else {
                format!("Grit Lv{}", self.iron_will)
            });
        }
        if parts.is_empty() {
            tr(lang, "均衡求生", "Balanced survival").into()
        } else {
            parts.join(" · ")
        }
    }
}

/// Faceless outfit colors from the original `L()` helper (`0xRRGGBB`).
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub hair: u32,
    pub top: u32,
    pub bottom: u32,
    pub shoes: u32,
    pub jacket: Option<u32>,
}

#[derive(Clone, Copy, Debug)]
pub struct Role {
    pub id: &'static str,
    pub name_zh: &'static str,
    pub name_en: &'static str,
    /// Male age, then female age.
    pub age: [u8; 2],
    pub name_m_zh: &'static str,
    pub name_m_en: &'static str,
    pub name_f_zh: &'static str,
    pub name_f_en: &'static str,
    pub blurb_zh: &'static str,
    pub blurb_en: &'static str,
    pub spawn: Spawn,
    pub dest: Dest,
    pub dest_zh: &'static str,
    pub dest_en: &'static str,
    pub skills: Skills,
    pub inv: &'static [(&'static str, u8)],
    pub look_m: Look,
    pub look_f: Look,
    pub perks_zh: &'static [&'static str],
    pub perks_en: &'static [&'static str],
}

impl Role {
    pub fn name(self, lang: Language) -> &'static str {
        tr(lang, self.name_zh, self.name_en)
    }

    pub fn given(self, gender: Gender, lang: Language) -> &'static str {
        match (gender, lang) {
            (Gender::Male, Language::ZhTw) => self.name_m_zh,
            (Gender::Male, Language::En) => self.name_m_en,
            (Gender::Female, Language::ZhTw) => self.name_f_zh,
            (Gender::Female, Language::En) => self.name_f_en,
        }
    }

    pub fn age_of(self, gender: Gender) -> u8 {
        self.age[gender.index()]
    }

    pub fn blurb(self, lang: Language) -> &'static str {
        tr(lang, self.blurb_zh, self.blurb_en)
    }

    pub fn perks(self, lang: Language) -> &'static [&'static str] {
        match lang {
            Language::ZhTw => self.perks_zh,
            Language::En => self.perks_en,
        }
    }

    #[allow(dead_code)]
    /// The Web's perks this build actually plays: no map reveal, no other
    /// starting points and no one-battery radio yet.
    pub fn played_perks(self, lang: Language) -> Vec<&'static str> {
        let played: &[usize] = match self.id {
            "office" | "nurse" => &[0],
            "student" | "jp" => &[0, 1],
            "courier" | "tech" => &[1, 2],
            _ => &[],
        };
        let perks = self.perks(lang);
        played
            .iter()
            .filter_map(|&i| perks.get(i).copied())
            .collect()
    }

    pub fn card_line(self, gender: Gender, lang: Language) -> String {
        format!("{}・{}", self.given(gender, lang), self.name(lang))
    }

    pub fn skill_summary(self, lang: Language) -> String {
        self.skills.summary(lang)
    }
}

const fn look(top: u32, bottom: u32, shoes: u32, jacket: Option<u32>) -> Look {
    Look {
        hair: 0x1a1410,
        top,
        bottom,
        shoes,
        jacket,
    }
}

pub static ROLES: [Role; 18] = [
    Role {
        id: "office",
        name_zh: "上班族",
        name_en: "Office worker",
        age: [31, 29],
        name_m_zh: "志偉",
        name_m_en: "Zhiwei",
        name_f_zh: "雅婷",
        name_f_en: "Yating",
        blurb_zh: "每天搭捷運到西門町的辦公大樓上班",
        blurb_en: "Takes the MRT to an office building in Ximending every day.",
        spawn: Spawn::Home,
        dest: Dest::Office,
        dest_zh: "公司（辦公大樓）",
        dest_en: "Workplace (office building)",
        skills: Skills {
            carry: 1.0,
            barter: 1,
            ..Skills::new()
        },
        inv: &[("coffee", 1), ("water", 1), ("noodle", 1)],
        look_m: look(0xeef0f4, 0x262a34, 0x111111, Some(0x262a34)),
        look_f: look(0xf2eee6, 0x3a3f4a, 0x111111, Some(0x3a3f4a)),
        perks_zh: &["背包正常", "議價 Lv1", "起點：自家"],
        perks_en: &["Standard backpack", "Barter Lv1", "Starts at home"],
    },
    Role {
        id: "student",
        name_zh: "學生",
        name_en: "Student",
        age: [17, 16],
        name_m_zh: "冠宇",
        name_m_en: "Guanyu",
        name_f_zh: "欣妤",
        name_f_en: "Xinyu",
        blurb_zh: "高中生，早上騎腳踏車去學校",
        blurb_en: "A high school student who cycles to school each morning.",
        spawn: Spawn::Home,
        dest: Dest::School,
        dest_zh: "學校",
        dest_en: "School",
        skills: Skills {
            carry: 1.1,
            rest: 1.5,
            sprint: 1.12,
            ..Skills::new()
        },
        inv: &[("snack", 2), ("sport", 1), ("water", 1)],
        look_m: look(0xf6f6f6, 0x1e2a50, 0x222222, None),
        look_f: look(0xf6f6f6, 0x1e2a50, 0x222222, None),
        perks_zh: &["體力恢復快", "衝刺 +12%", "背包稍大（書包）"],
        perks_en: &[
            "Faster recovery",
            "Sprint +12%",
            "Slightly larger backpack (schoolbag)",
        ],
    },
    Role {
        id: "courier",
        name_zh: "外送員",
        name_en: "Delivery rider",
        age: [32, 26],
        name_m_zh: "阿明",
        name_m_en: "A-Ming",
        name_f_zh: "佳琪",
        name_f_en: "Jiaqi",
        blurb_zh: "機車就停在巷口，閉著眼都認得萬華的巷子",
        blurb_en: "Your scooter is parked at the alley entrance. You know Wanhua's lanes by heart.",
        spawn: Spawn::Scooter,
        dest: Dest::Delivery,
        dest_zh: "外送取餐點",
        dest_en: "Delivery pickup point",
        skills: Skills {
            ride: 1.25,
            streets: true,
            carry: 0.75,
            sprint: 1.08,
            ..Skills::new()
        },
        inv: &[("water", 1), ("cupnoodle", 1), ("knife", 1)],
        look_m: look(0x3a7a5a, 0x2a2a30, 0xe8e8e8, Some(0x2f6a4c)),
        look_f: look(0x3a7a5a, 0x2a2a30, 0xe8e8e8, Some(0x2f6a4c)),
        perks_zh: &["熟悉街道（地圖全開）", "騎車更快", "衝刺 +8%", "背包小"],
        perks_en: &[
            "Knows the streets (full map revealed)",
            "Faster riding",
            "Sprint +8%",
            "Small backpack",
        ],
    },
    Role {
        id: "nurse",
        name_zh: "護理師",
        name_en: "Nurse",
        age: [29, 27],
        name_m_zh: "柏翰",
        name_m_en: "Bohan",
        name_f_zh: "小雯",
        name_f_en: "Xiaowen",
        blurb_zh: "值完夜班在醫院宿舍醒來",
        blurb_en: "Wakes up in the hospital dorm after a night shift.",
        spawn: Spawn::Hospital,
        dest: Dest::Hospital,
        dest_zh: "醫院急診",
        dest_en: "Hospital emergency room",
        skills: Skills {
            medic: 2,
            iron_will: 1,
            ..Skills::new()
        },
        inv: &[("bandage", 4), ("pill", 2), ("medkit", 1), ("water", 1)],
        look_m: look(0x5a9ab0, 0x5a9ab0, 0xf4f4f4, None),
        look_f: look(0xd890a8, 0xd890a8, 0xf4f4f4, None),
        perks_zh: &["醫療技能：包紮效果加倍", "毅力 Lv1", "起點：醫院宿舍"],
        perks_en: &[
            "Medical skill: double bandage effectiveness",
            "Grit Lv1",
            "Starts at the hospital dorm",
        ],
    },
    Role {
        id: "tech",
        name_zh: "水電師傅",
        name_en: "Maintenance technician",
        age: [45, 41],
        name_m_zh: "阿財",
        name_m_en: "A-Cai",
        name_f_zh: "淑芬",
        name_f_en: "Shufen",
        blurb_zh: "修電修水、開鎖接線都會，今天要去工地",
        blurb_en: "Skilled in plumbing, wiring, lockpicking and hot-wiring. Heading to a worksite today.",
        spawn: Spawn::Home,
        dest: Dest::Site,
        dest_zh: "工地",
        dest_en: "Construction site",
        skills: Skills {
            repair: 2,
            lockpick: true,
            fortify: 1,
            ..Skills::new()
        },
        inv: &[("hammer", 1), ("pipe", 1), ("plank", 2), ("water", 1)],
        look_m: look(0x5a6a7a, 0x3a4048, 0xe8e8e8, None),
        look_f: look(0x6a7a8a, 0x3a4048, 0xe8e8e8, None),
        perks_zh: &[
            "修理：無線電只需 1 顆電池",
            "開鎖／接線發動",
            "防禦 Lv1",
            "工具箱",
        ],
        perks_en: &[
            "Repair: radios need only 1 battery",
            "Lockpicking / hot-wiring",
            "Fortify Lv1",
            "Toolbox",
        ],
    },
    Role {
        id: "jp",
        name_zh: "日籍駐在員",
        name_en: "Japanese expat engineer",
        age: [36, 33],
        name_m_zh: "佐藤健太",
        name_m_en: "Kenta Sato",
        name_f_zh: "高木美咲",
        name_f_en: "Misaki Takagi",
        blurb_zh: "日商公司派駐台北的工程師，在萬華住了五年，台語聽得懂一點",
        blurb_en: "An engineer posted to Taipei by a Japanese company; five years in Wanhua, understands a little Taiwanese.",
        spawn: Spawn::Home,
        dest: Dest::Office,
        dest_zh: "公司（辦公大樓）",
        dest_en: "Workplace (office building)",
        skills: Skills {
            carry: 1.0,
            stealth: 1,
            radio_boost: 1,
            ..Skills::new()
        },
        inv: &[("cracker", 1), ("water", 1), ("battery", 1)],
        look_m: look(0xdfe4e8, 0x2b2f3a, 0x1a1a1a, Some(0x4a5260)),
        look_f: look(0xf0ece4, 0x4a4038, 0x2a2220, Some(0x7a6a58)),
        perks_zh: &[
            "熟識沿岸救援隊：開局知道聯絡員的位置",
            "潛行 Lv1 · 偵察 Lv1",
            "多帶一顆電池",
        ],
        perks_en: &[
            "Knows River Relief: starts knowing the liaison's location",
            "Stealth Lv1 · Recon Lv1",
            "Carries a spare battery",
        ],
    },
    Role {
        id: "firefighter",
        name_zh: "消防員",
        name_en: "Firefighter",
        age: [34, 31],
        name_m_zh: "建宏",
        name_m_en: "Jianhong",
        name_f_zh: "佩珊",
        name_f_en: "Peishan",
        blurb_zh: "萬華消防分隊隊員，剛結束夜勤救災準備返家",
        blurb_en: "Wanhua fire station responder heading back after an overnight rescue shift.",
        spawn: Spawn::Home,
        dest: Dest::Site,
        dest_zh: "消防分隊",
        dest_en: "Fire station",
        skills: Skills {
            melee: 1.25,
            armor_res: 2,
            carry: 1.15,
            fortify: 1,
            ..Skills::new()
        },
        inv: &[
            ("fireaxe", 1),
            ("helmet", 1),
            ("mask", 1),
            ("bandage", 2),
            ("water", 1),
        ],
        look_m: look(0x1f2d42, 0x222831, 0x141414, Some(0xc93b2b)),
        look_f: look(0x1f2d42, 0x222831, 0x141414, Some(0xc93b2b)),
        perks_zh: &["抗傷 Lv2 · 近戰 +25%", "負重 +15% · 配發消防太平斧與頭盔"],
        perks_en: &[
            "Armor Lv2 · Melee +25%",
            "Carry +15% · Starts with fire axe & helmet",
        ],
    },
    Role {
        id: "police",
        name_zh: "員警",
        name_en: "Police officer",
        age: [33, 28],
        name_m_zh: "承翰",
        name_m_en: "Chenghan",
        name_f_zh: "詠晴",
        name_f_en: "Yongqing",
        blurb_zh: "萬華分局線上巡邏警員，腰間配著警用防身裝具",
        blurb_en: "Wanhua Precinct patrol officer carrying duty sidearm and gear.",
        spawn: Spawn::Home,
        dest: Dest::Office,
        dest_zh: "分局派出所",
        dest_en: "Police precinct",
        skills: Skills {
            marksmanship: 1.25,
            armor_res: 1,
            sprint: 1.06,
            ..Skills::new()
        },
        inv: &[
            ("glock19", 1),
            ("a9", 15),
            ("baton", 1),
            ("pvest", 1),
            ("water", 1),
        ],
        look_m: look(0x2d4363, 0x1d2633, 0x111111, Some(0x203148)),
        look_f: look(0x2d4363, 0x1d2633, 0x111111, Some(0x203148)),
        perks_zh: &["射擊 +25% · 抗傷 Lv1", "配發 Glock 19、警用甩棍與防彈背心"],
        perks_en: &[
            "Aim +25% · Armor Lv1",
            "Starts with Glock 19, baton & police vest",
        ],
    },
    Role {
        id: "reservist",
        name_zh: "退伍義務役",
        name_en: "Military reservist",
        age: [27, 25],
        name_m_zh: "冠廷",
        name_m_en: "Guanting",
        name_f_zh: "若晴",
        name_f_en: "Ruoqing",
        blurb_zh: "剛退伍的義務役憲兵，開槍和找掩護還沒生疏",
        blurb_en: "Just out of national service in the military police; still remembers how to shoot and take cover.",
        spawn: Spawn::Home,
        dest: Dest::Site,
        dest_zh: "民防集結點",
        dest_en: "Civil defense rally point",
        skills: Skills {
            marksmanship: 1.18,
            melee: 1.15,
            armor_res: 1,
            iron_will: 1,
            ..Skills::new()
        },
        inv: &[
            ("tknife", 1),
            ("rocvest", 1),
            ("ration", 1),
            ("bandage", 2),
            ("water", 1),
        ],
        look_m: look(0x465239, 0x36402c, 0x181915, Some(0x3a4330)),
        look_f: look(0x465239, 0x36402c, 0x181915, Some(0x3a4330)),
        perks_zh: &[
            "射擊 +18% · 近戰 +15%",
            "抗傷 Lv1 · 配發戰術折刀與三級防彈背心",
        ],
        perks_en: &[
            "Aim +18% · Melee +15%",
            "Armor Lv1 · Tactical knife & Level-III vest",
        ],
    },
    Role {
        id: "chef",
        name_zh: "夜市攤販",
        name_en: "Night-market vendor",
        age: [42, 39],
        name_m_zh: "阿宗",
        name_m_en: "A-Zong",
        name_f_zh: "美玲",
        name_f_en: "Meiling",
        blurb_zh: "廣州街夜市擺攤二十年，精打細算又擅長打包物資",
        blurb_en: "Twenty years running a Guangzhou Street stall; sharp at bargaining and packing supplies.",
        spawn: Spawn::Home,
        dest: Dest::Delivery,
        dest_zh: "夜市攤位",
        dest_en: "Night-market stall",
        skills: Skills {
            barter: 2,
            scavenge: 1,
            carry: 1.2,
            iron_will: 1,
            ..Skills::new()
        },
        inv: &[("bento", 1), ("cstove", 1), ("butane", 1), ("knife", 1)],
        look_m: look(0xf2efe9, 0x272a2e, 0x1b1d20, Some(0x8c2f26)),
        look_f: look(0xf2efe9, 0x272a2e, 0x1b1d20, Some(0x8c2f26)),
        perks_zh: &["議價 Lv2 · 搜刮 Lv1", "負重 +20% · 自備卡式爐"],
        perks_en: &[
            "Barter Lv2 · Scavenge Lv1",
            "Carry +20% · Portable stove kit",
        ],
    },
    Role {
        id: "doctor",
        name_zh: "外科醫師",
        name_en: "Trauma surgeon",
        age: [38, 35],
        name_m_zh: "宇軒",
        name_m_en: "Yuxuan",
        name_f_zh: "依潔",
        name_f_en: "Yijie",
        blurb_zh: "和平醫院急診的外科醫師，身上帶著急救用品",
        blurb_en: "An ER surgeon at Heping Hospital, carrying trauma supplies.",
        spawn: Spawn::Hospital,
        dest: Dest::Hospital,
        dest_zh: "和平醫院急診",
        dest_en: "Heping Hospital ER",
        skills: Skills {
            medic: 2,
            iron_will: 2,
            carry: 1.05,
            ..Skills::new()
        },
        inv: &[("medkit", 2), ("bandage", 3), ("pill", 2), ("coffee", 1)],
        look_m: look(0x3b7a8c, 0x2f5f6e, 0xeef2f4, Some(0xf4f6f8)),
        look_f: look(0x3b7a8c, 0x2f5f6e, 0xeef2f4, Some(0xf4f6f8)),
        perks_zh: &["醫療 Lv2 · 毅力 Lv2", "攜帶大量急救包 · 醫院出發"],
        perks_en: &[
            "Medic Lv2 · Grit Lv2",
            "Extra trauma kits · Starts at hospital",
        ],
    },
    Role {
        id: "mechanic",
        name_zh: "機車行老闆",
        name_en: "Scooter mechanic",
        age: [46, 40],
        name_m_zh: "黑手豪",
        name_m_en: "Mechanic Hao",
        name_f_zh: "佩儀",
        name_f_en: "Peiyi",
        blurb_zh: "在西園路巷口開機車行，發電機和老車都修過",
        blurb_en: "Runs a scooter shop off Xiyuan Road; has fixed generators and old cars.",
        spawn: Spawn::Scooter,
        dest: Dest::Site,
        dest_zh: "機車修配行",
        dest_en: "Scooter repair shop",
        skills: Skills {
            repair: 2,
            lockpick: true,
            ride: 1.18,
            fortify: 2,
            ..Skills::new()
        },
        inv: &[
            ("wrench", 1),
            ("mhelmet", 1),
            ("patch", 1),
            ("gas", 1),
            ("scrap", 2),
        ],
        look_m: look(0x46505c, 0x252d3a, 0x241d17, Some(0xb85c28)),
        look_f: look(0x46505c, 0x252d3a, 0x241d17, Some(0xb85c28)),
        perks_zh: &[
            "修繕 Lv2 · 開鎖 · 防禦 Lv2",
            "配發大型板手與安全帽 · 機車旁出發",
        ],
        perks_en: &[
            "Repair Lv2 · Lockpick · Fortify Lv2",
            "Heavy wrench & helmet · Starts by scooter",
        ],
    },
    Role {
        id: "reporter",
        name_zh: "新聞記者",
        name_en: "Field journalist",
        age: [30, 28],
        name_m_zh: "宥廷",
        name_m_en: "Youting",
        name_f_zh: "語恬",
        name_f_en: "Yutian",
        blurb_zh: "跑台北社會線的攝影記者，熟悉巷道捷徑也習慣低調跟拍",
        blurb_en: "Taipei beat photojournalist who knows alley shortcuts and stays unseen.",
        spawn: Spawn::Home,
        dest: Dest::Office,
        dest_zh: "新聞採訪車",
        dest_en: "Press van",
        skills: Skills {
            stealth: 2,
            radio_boost: 2,
            streets: true,
            sprint: 1.08,
            ..Skills::new()
        },
        inv: &[("radio", 1), ("battery", 1), ("coffee", 1), ("water", 1)],
        look_m: look(0xd8dde2, 0x595140, 0x222226, Some(0x28323d)),
        look_f: look(0xd8dde2, 0x595140, 0x222226, Some(0x28323d)),
        perks_zh: &["潛行 Lv2 · 偵察 Lv2 · 熟路", "衝刺 +8% · 附收音機"],
        perks_en: &[
            "Stealth Lv2 · Recon Lv2 · Streetwise",
            "Sprint +8% · Carries radio",
        ],
    },
    Role {
        id: "coach",
        name_zh: "健身教練",
        name_en: "Athletics coach",
        age: [29, 27],
        name_m_zh: "子豪",
        name_m_en: "Zihao",
        name_f_zh: "思涵",
        name_f_en: "Sihan",
        blurb_zh: "健身教練，每天清早從板橋過橋到萬華跑步",
        blurb_en: "A fitness coach who runs across the bridge from Banqiao into Wanhua every morning.",
        spawn: Spawn::Home,
        dest: Dest::School,
        dest_zh: "運動中心",
        dest_en: "Sports center",
        skills: Skills {
            sprint: 1.25,
            melee: 1.25,
            carry: 1.25,
            rest: 1.35,
            ..Skills::new()
        },
        inv: &[("bat", 1), ("sport", 2), ("cracker", 1), ("water", 1)],
        look_m: look(0x2d7d8a, 0x1d232a, 0xeb6a2b, None),
        look_f: look(0x2d7d8a, 0x1d232a, 0xeb6a2b, None),
        perks_zh: &["衝刺 +25% · 近戰 +25%", "負重 +25% · 休養 +35%"],
        perks_en: &["Sprint +25% · Melee +25%", "Carry +25% · Rest +35%"],
    },
    Role {
        id: "temple",
        name_zh: "宮廟主委",
        name_en: "Temple steward",
        age: [56, 53],
        name_m_zh: "阿清伯",
        name_m_en: "Uncle A-Qing",
        name_f_zh: "素珠姐",
        name_f_en: "Auntie Suzhu",
        blurb_zh: "龍山寺附近宮廟的主委，人頭熟，廟裡存著不少東西",
        blurb_en: "Chairs a temple committee near Longshan; knows everyone, and the temple keeps stores.",
        spawn: Spawn::Home,
        dest: Dest::Site,
        dest_zh: "宮廟廣場",
        dest_en: "Temple courtyard",
        skills: Skills {
            fortify: 2,
            barter: 2,
            iron_will: 1,
            ..Skills::new()
        },
        inv: &[("crowbar", 1), ("plank", 2), ("hammer", 1), ("tea", 2)],
        look_m: Look {
            hair: 0x4a4642,
            ..look(0xd4c6aa, 0x2c2824, 0x1c1917, Some(0x7a2b24))
        },
        look_f: Look {
            hair: 0x4a4642,
            ..look(0xd4c6aa, 0x2c2824, 0x1c1917, Some(0x7a2b24))
        },
        perks_zh: &["防禦 Lv2 · 議價 Lv2", "毅力 Lv1 · 封門低噪音"],
        perks_en: &["Fortify Lv2 · Barter Lv2", "Grit Lv1 · Quiet barricading"],
    },
    Role {
        id: "pharmacist",
        name_zh: "藥師",
        name_en: "Community pharmacist",
        age: [35, 32],
        name_m_zh: "秉憲",
        name_m_en: "Bingxian",
        name_f_zh: "郁婷",
        name_f_en: "Yuting",
        blurb_zh: "和平西路老藥局的藥師，知道附近哪裡找得到藥",
        blurb_en: "Pharmacist at an old shop on Heping West Road; knows where medicine can still be found.",
        spawn: Spawn::Home,
        dest: Dest::Hospital,
        dest_zh: "社區藥局",
        dest_en: "Neighborhood pharmacy",
        skills: Skills {
            medic: 1,
            scavenge: 2,
            barter: 1,
            ..Skills::new()
        },
        inv: &[("pill", 3), ("bandage", 3), ("mask", 2), ("water", 1)],
        look_m: look(0x689e8c, 0x2b3338, 0xe6e8ea, Some(0xf2f4f2)),
        look_f: look(0x689e8c, 0x2b3338, 0xe6e8ea, Some(0xf2f4f2)),
        perks_zh: &["搜刮 Lv2 · 醫療 Lv1", "議價 Lv1 · 藥局補給"],
        perks_en: &["Scavenge Lv2 · Medic Lv1", "Barter Lv1 · Pharmacy kit"],
    },
    Role {
        id: "droneop",
        name_zh: "無人機飛手",
        name_en: "Drone operator",
        age: [26, 24],
        name_m_zh: "宇辰",
        name_m_en: "Yuchen",
        name_f_zh: "沛瑜",
        name_f_en: "Peiyu",
        blurb_zh: "接空拍和測繪工作的飛手，背包裡都是電池和圖傳模組",
        blurb_en: "Flies drones for aerial photo and mapping jobs; the pack is full of batteries and video links.",
        spawn: Spawn::Home,
        dest: Dest::Office,
        dest_zh: "工作室天台",
        dest_en: "Studio rooftop",
        skills: Skills {
            radio_boost: 2,
            repair: 1,
            stealth: 1,
            scavenge: 1,
            ..Skills::new()
        },
        inv: &[("radio", 1), ("lipo", 1), ("vtx", 1), ("powerbank", 1)],
        look_m: look(0x323742, 0x1c1f26, 0x181a1f, Some(0xd96b27)),
        look_f: look(0x323742, 0x1c1f26, 0x181a1f, Some(0xd96b27)),
        perks_zh: &["偵察 Lv2 · 修繕 Lv1", "潛行 Lv1 · 搜刮 Lv1"],
        perks_en: &["Recon Lv2 · Repair Lv1", "Stealth Lv1 · Scavenge Lv1"],
    },
    Role {
        id: "mountaineer",
        name_zh: "山岳嚮導",
        name_en: "Alpine guide",
        age: [39, 36],
        name_m_zh: "世傑",
        name_m_en: "Shijie",
        name_f_zh: "曉嵐",
        name_f_en: "Xiaolan",
        blurb_zh: "剛從大屯山下山回台北的登山嚮導，習慣雨夜趕路，吃得少也撐得住",
        blurb_en: "A mountain guide just down from Datun; used to walking through rainy nights on little food and water.",
        spawn: Spawn::Home,
        dest: Dest::Site,
        dest_zh: "登山補給站",
        dest_en: "Outdoor supply hub",
        skills: Skills {
            carry: 1.25,
            iron_will: 2,
            scavenge: 2,
            sprint: 1.12,
            armor_res: 1,
            ..Skills::new()
        },
        inv: &[("machete", 1), ("poncho", 1), ("ration", 1), ("water", 2)],
        look_m: look(0x355e4b, 0x3a3228, 0x4d3320, Some(0xc47d24)),
        look_f: look(0x355e4b, 0x3a3228, 0x4d3320, Some(0xc47d24)),
        perks_zh: &[
            "搜刮 Lv2 · 毅力 Lv2 · 負重 +25%",
            "衝刺 +12% · 配發開山刀與雨衣",
        ],
        perks_en: &[
            "Scavenge Lv2 · Grit Lv2 · Carry +25%",
            "Sprint +12% · Taiwanese machete & poncho",
        ],
    },
];

/// Unknown ids fall through to the courier, matching `roleById`.
pub fn role_by_id(id: Option<&str>) -> &'static Role {
    id.and_then(|id| ROLES.iter().find(|role| role.id == id))
        .unwrap_or(&ROLES[2])
}

/// Who the title screen has picked. The menu starts on the first card (office worker).
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectedRole {
    pub id: &'static str,
    pub gender: Gender,
}

impl Default for SelectedRole {
    fn default() -> Self {
        Self {
            id: ROLES[0].id,
            gender: Gender::Male,
        }
    }
}

impl SelectedRole {
    pub fn role(self) -> &'static Role {
        role_by_id(Some(self.id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_role_is_the_courier() {
        assert_eq!(role_by_id(None).id, "courier");
        assert_eq!(role_by_id(Some("nope")).id, "courier");
        assert_eq!(role_by_id(Some("nurse")).spawn, Spawn::Hospital);
        assert!(role_by_id(Some("tech")).skills.lockpick);
        assert_eq!(role_by_id(Some("nurse")).skills.medic, 2);
        assert!(role_by_id(Some("courier")).skills.streets);
        assert_eq!(role_by_id(Some("office")).look_m.top, 0xeef0f4);
        assert_eq!(ROLES.len(), 18);
    }

    #[test]
    fn all_eighteen_roles_have_unique_ids_names_and_skills() {
        let mut ids = std::collections::HashSet::new();
        for role in &ROLES {
            assert!(ids.insert(role.id), "duplicate role id {}", role.id);
            assert_eq!(role_by_id(Some(role.id)).id, role.id);
            for gender in [Gender::Male, Gender::Female] {
                for lang in [Language::ZhTw, Language::En] {
                    assert!(!role.given(gender, lang).is_empty());
                    assert!(!role.blurb(lang).is_empty());
                    assert!(!role.skill_summary(lang).is_empty());
                }
            }
        }
        assert_eq!(ids.len(), 18);
    }
}
