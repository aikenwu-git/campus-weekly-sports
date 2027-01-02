//! Chinese broadcast translations and official team/club colors for F1, NBA, UCL, EPL, LoL, VCT, and World Cup.

const F1_TEAMS: &[(&str, &str, &str)] = &[
    ("Mercedes", "梅赛德斯", "#27F4D2"),
    ("Red Bull", "红牛", "#3671C6"),
    ("Red Bull Racing", "红牛", "#3671C6"),
    ("Ferrari", "法拉利", "#E8002D"),
    ("McLaren", "迈凯伦", "#FF8000"),
    ("Aston Martin", "阿斯顿·马丁", "#229971"),
    ("Alpine F1 Team", "阿尔派", "#FF87BC"),
    ("Alpine", "阿尔派", "#FF87BC"),
    ("Williams", "威廉姆斯", "#64C4FF"),
    ("RB F1 Team", "小红牛", "#6692FF"),
    ("Racing Bulls", "小红牛", "#6692FF"),
    ("Sauber", "索伯", "#52E252"),
    ("Kick Sauber", "索伯", "#52E252"),
    ("Audi", "奥迪", "#E11D48"),
    ("Haas F1 Team", "哈斯", "#B6BABD"),
    ("Haas", "哈斯", "#B6BABD"),
    ("Cadillac", "凯迪拉克", "#D4AF37"),
    ("Cadillac F1 Team", "凯迪拉克", "#D4AF37"),
];

const F1_DRIVERS: &[(&str, &str)] = &[
    ("Verstappen", "维斯塔潘"),
    ("Norris", "诺里斯"),
    ("Piastri", "皮亚斯特里"),
    ("Hamilton", "汉密尔顿"),
    ("Leclerc", "勒克莱尔"),
    ("Russell", "拉塞尔"),
    ("Antonelli", "安东内利"),
    ("Alonso", "阿隆索"),
    ("Stroll", "斯特罗尔"),
    ("Sainz", "塞恩斯"),
    ("Albon", "阿尔本"),
    ("Gasly", "加斯利"),
    ("Ocon", "奥康"),
    ("Tsunoda", "角田裕毅"),
    ("Lawson", "劳森"),
    ("Bearman", "贝尔曼"),
    ("Bortoleto", "博托莱托"),
    ("Hadjar", "哈贾尔"),
    ("Hulkenberg", "霍肯伯格"),
    ("Hülkenberg", "霍肯伯格"),
    ("Colapinto", "科拉平托"),
    ("Doohan", "杜汉"),
    ("Bottas", "博塔斯"),
    ("Perez", "佩雷兹"),
    ("Pérez", "佩雷兹"),
    ("Zhou", "周冠宇"),
    ("Lindblad", "林德布拉德"),
];

const F1_RACES: &[(&str, &str)] = &[
    ("Australian Grand Prix", "澳大利亚大奖赛"),
    ("Chinese Grand Prix", "中国大奖赛"),
    ("Japanese Grand Prix", "日本大奖赛"),
    ("Bahrain Grand Prix", "巴林大奖赛"),
    ("Saudi Arabian Grand Prix", "沙特大奖赛"),
    ("Miami Grand Prix", "迈阿密大奖赛"),
    ("Emilia Romagna Grand Prix", "伊莫拉大奖赛"),
    ("Monaco Grand Prix", "摩纳哥大奖赛"),
    ("Spanish Grand Prix", "西班牙大奖赛"),
    ("Canadian Grand Prix", "加拿大大奖赛"),
    ("Austrian Grand Prix", "奥地利大奖赛"),
    ("British Grand Prix", "英国大奖赛"),
    ("Belgian Grand Prix", "比利时大奖赛"),
    ("Hungarian Grand Prix", "匈牙利大奖赛"),
    ("Dutch Grand Prix", "荷兰大奖赛"),
    ("Italian Grand Prix", "意大利大奖赛"),
    ("Madrid Grand Prix", "马德里大奖赛"),
    ("Azerbaijan Grand Prix", "阿塞拜疆大奖赛"),
    ("Singapore Grand Prix", "新加坡大奖赛"),
    ("United States Grand Prix", "美国大奖赛"),
    ("Mexico City Grand Prix", "墨西哥城大奖赛"),
    ("São Paulo Grand Prix", "圣保罗大奖赛"),
    ("Sao Paulo Grand Prix", "圣保罗大奖赛"),
    ("Las Vegas Grand Prix", "拉斯维加斯大奖赛"),
    ("Qatar Grand Prix", "卡塔尔大奖赛"),
    ("Abu Dhabi Grand Prix", "阿布扎比大奖赛"),
];

const NBA_TEAMS: &[(&str, &str, &str)] = &[
    ("Atlanta Hawks", "老鹰", "#E03A3E"),
    ("Boston Celtics", "凯尔特人", "#007A33"),
    ("Brooklyn Nets", "篮网", "#94A3B8"),
    ("Charlotte Hornets", "黄蜂", "#00788C"),
    ("Chicago Bulls", "公牛", "#CE1141"),
    ("Cleveland Cavaliers", "骑士", "#860038"),
    ("Dallas Mavericks", "独行侠", "#00538C"),
    ("Denver Nuggets", "掘金", "#FEC524"),
    ("Detroit Pistons", "活塞", "#C8102E"),
    ("Golden State Warriors", "勇士", "#1D428A"),
    ("Houston Rockets", "火箭", "#CE1141"),
    ("Indiana Pacers", "步行者", "#FDBB30"),
    ("LA Clippers", "快船", "#C8102E"),
    ("Los Angeles Clippers", "快船", "#C8102E"),
    ("Los Angeles Lakers", "湖人", "#FDB927"),
    ("Memphis Grizzlies", "灰熊", "#5D76A9"),
    ("Miami Heat", "热火", "#98002E"),
    ("Milwaukee Bucks", "雄鹿", "#00471B"),
    ("Minnesota Timberwolves", "森林狼", "#236192"),
    ("New Orleans Pelicans", "鹈鹕", "#C8102E"),
    ("New York Knicks", "尼克斯", "#F58426"),
    ("Oklahoma City Thunder", "雷霆", "#007AC1"),
    ("Orlando Magic", "魔术", "#0077C0"),
    ("Philadelphia 76ers", "76人", "#006BB6"),
    ("Phoenix Suns", "太阳", "#E56020"),
    ("Portland Trail Blazers", "开拓者", "#E03A3E"),
    ("Sacramento Kings", "国王", "#5A2D81"),
    ("San Antonio Spurs", "马刺", "#94A3B8"),
    ("Toronto Raptors", "猛龙", "#CE1141"),
    ("Utah Jazz", "爵士", "#753BBD"),
    ("Washington Wizards", "奇才", "#002B5C"),
];

const UCL_CLUBS: &[(&str, &str, &str)] = &[
    ("Real Madrid", "皇家马德里", "#F5C451"),
    ("Barcelona", "巴塞罗那", "#A50044"),
    ("Atlético Madrid", "马德里竞技", "#CB3524"),
    ("Atletico Madrid", "马德里竞技", "#CB3524"),
    ("Athletic Club", "毕尔巴鄂竞技", "#EE2523"),
    ("Villarreal", "比利亚雷亚尔", "#FFE114"),
    ("Real Betis", "皇家贝蒂斯", "#0BB363"),
    ("Bayern Munich", "拜仁慕尼黑", "#DC052D"),
    ("Borussia Dortmund", "多特蒙德", "#FDE100"),
    ("Bayer Leverkusen", "勒沃库森", "#E32221"),
    ("RB Leipzig", "莱比锡", "#DD0741"),
    ("Eintracht Frankfurt", "法兰克福", "#E1000F"),
    ("VfB Stuttgart", "斯图加特", "#E32219"),
    ("Manchester City", "曼城", "#6CABDD"),
    ("Arsenal", "阿森纳", "#EF0107"),
    ("Liverpool", "利物浦", "#C8102E"),
    ("Chelsea", "切尔西", "#034694"),
    ("Tottenham Hotspur", "热刺", "#CBD5E1"),
    ("Aston Villa", "阿斯顿维拉", "#95BFE5"),
    ("Newcastle United", "纽卡斯尔联", "#94A3B8"),
    ("Manchester United", "曼联", "#DA291C"),
    ("Paris Saint-Germain", "巴黎圣日耳曼", "#004170"),
    ("Monaco", "摩纳哥", "#E51B24"),
    ("AS Monaco", "摩纳哥", "#E51B24"),
    ("Marseille", "马赛", "#2FAEE0"),
    ("Lille", "里尔", "#E01E13"),
    ("Inter Milan", "国际米兰", "#010E80"),
    ("Internazionale", "国际米兰", "#010E80"),
    ("AC Milan", "AC米兰", "#FB090B"),
    ("Juventus", "尤文图斯", "#CBD5E1"),
    ("Atalanta", "亚特兰大", "#1E71B8"),
    ("Napoli", "那不勒斯", "#12A0D7"),
    ("Roma", "罗马", "#F0BC42"),
    ("Lazio", "拉齐奥", "#87D8F7"),
    ("Bologna", "博洛尼亚", "#9F1F33"),
    ("Como", "科莫", "#2563EB"),
    ("Benfica", "本菲卡", "#E11D48"),
    ("Sporting CP", "葡萄牙体育", "#008057"),
    ("FC Porto", "波尔图", "#00428C"),
    ("Ajax", "阿贾克斯", "#D2122E"),
    ("PSV Eindhoven", "埃因霍温", "#ED1C24"),
    ("Feyenoord", "费耶诺德", "#EE1C25"),
    ("Celtic", "凯尔特人", "#018749"),
    ("Club Brugge", "布鲁日", "#0066B3"),
    ("Galatasaray", "加拉塔萨雷", "#FDB913"),
    ("Fenerbahçe", "费内巴切", "#FFED00"),
    ("Olympiacos", "奥林匹亚科斯", "#E11D48"),
    ("Shakhtar Donetsk", "顿涅茨克矿工", "#F97316"),
    ("Red Bull Salzburg", "萨尔茨堡红牛", "#DD0741"),
    ("Sparta Prague", "布拉格斯巴达", "#B91C1C"),
    ("Slavia Prague", "布拉格斯拉维亚", "#DC2626"),
    ("Nottingham Forest", "诺丁汉森林", "#DD0000"),
    ("Brighton & Hove Albion", "布莱顿", "#0057B8"),
    ("Brighton", "布莱顿", "#0057B8"),
    ("Fulham", "富勒姆", "#94A3B8"),
    ("Brentford", "布伦特福德", "#E30613"),
    ("AFC Bournemouth", "伯恩茅斯", "#DA291C"),
    ("Bournemouth", "伯恩茅斯", "#DA291C"),
    ("Crystal Palace", "水晶宫", "#1B458F"),
    ("West Ham United", "西汉姆联", "#7A263A"),
    ("Everton", "埃弗顿", "#003399"),
    ("Wolverhampton Wanderers", "狼队", "#FDB913"),
    ("Wolves", "狼队", "#FDB913"),
    ("Leicester City", "莱斯特城", "#003090"),
    ("Ipswich Town", "伊普斯维奇", "#0033A0"),
    ("Southampton", "南安普顿", "#D71920"),
    ("Leeds United", "利兹联", "#FFCD00"),
    ("Sunderland", "桑德兰", "#EB172B"),
    ("Burnley", "伯恩利", "#6C1D45"),
    ("Sheffield United", "谢菲尔德联", "#EE2737"),
    ("Hull City", "赫尔城", "#F59E0B"),
    ("Middlesbrough", "米德尔斯堡", "#DC2626"),
    ("Coventry City", "考文垂", "#38BDF8"),
    ("Norwich City", "诺维奇", "#FACC15"),
    ("Watford", "沃特福德", "#FBBF24"),
    ("West Bromwich Albion", "西布朗", "#1E3A8A"),
    ("Bristol City", "布里斯托尔城", "#E11D48"),
    ("Stoke City", "斯托克城", "#DC2626"),
    ("Blackburn Rovers", "布莱克本", "#2563EB"),
    ("Millwall", "米尔沃尔", "#1D4ED8"),
    ("Preston North End", "普雷斯顿", "#CBD5E1"),
    ("Swansea City", "斯旺西", "#CBD5E1"),
    ("Cardiff City", "卡迪夫城", "#2563EB"),
    ("Derby County", "德比郡", "#CBD5E1"),
    ("Portsmouth", "朴茨茅斯", "#2563EB"),
    ("Luton Town", "卢顿", "#F97316"),
    ("Queens Park Rangers", "女王公园巡游者", "#2563EB"),
    ("Sheffield Wednesday", "谢周三", "#2563EB"),
    ("Birmingham City", "伯明翰", "#2563EB"),
    ("Wrexham", "雷克瑟姆", "#DC2626"),
    ("Charlton Athletic", "查尔顿", "#DC2626"),
    ("Argentina", "阿根廷", "#75AADB"),
    ("France", "法国", "#002395"),
    ("Spain", "西班牙", "#AA151B"),
    ("England", "英格兰", "#CBD5E1"),
    ("Brazil", "巴西", "#FFDF00"),
    ("Germany", "德国", "#F59E0B"),
    ("Portugal", "葡萄牙", "#E42518"),
    ("Netherlands", "荷兰", "#FF6600"),
    ("Italy", "意大利", "#0064AA"),
    ("Belgium", "比利时", "#E30613"),
    ("Croatia", "克罗地亚", "#EF4444"),
    ("Uruguay", "乌拉圭", "#5CBFEB"),
    ("Colombia", "哥伦比亚", "#FCD116"),
    ("Japan", "日本", "#0033A0"),
    ("South Korea", "韩国", "#CD2E3A"),
    ("China PR", "中国", "#DE2910"),
    ("China", "中国", "#DE2910"),
    ("United States", "美国", "#3C3B6E"),
    ("Mexico", "墨西哥", "#006847"),
    ("Morocco", "摩洛哥", "#C1272D"),
];

const VCT_TEAM_COLORS: &[(&str, &str, &str)] = &[
    ("EDward Gaming", "EDG · 爱德华电竞", "#E11D48"),
    ("Bilibili Gaming", "BLG · 哔哩哔哩", "#38BDF8"),
    ("FunPlus Phoenix", "FPX · 趣加凤凰", "#EF4444"),
    ("Trace Esports", "TE · 溯电竞", "#F97316"),
    ("Wolves Esports", "WOL · 狼队", "#FDB913"),
    ("JD Gaming", "JDG · 京东电竞", "#DC2626"),
    ("Dragon Ranger Gaming", "DRG · 龙之游侠", "#10B981"),
    ("Titan Esports Club", "TEC · 泰坦", "#6366F1"),
    ("All Gamers", "AG · 超玩会", "#EF4444"),
    ("Nova Esports", "NOVA", "#8B5CF6"),
    ("XLG Esports", "XLG · 希莱电竞", "#22D3EE"),
    ("Xi Lai Gaming", "XLG · 希莱电竞", "#22D3EE"),
    ("TYLOO", "TYLOO · 天禄", "#DC2626"),
    ("Sentinels", "SEN · 哨兵", "#CE1141"),
    ("Paper Rex", "PRX", "#EC4899"),
    ("Gen.G", "GEN", "#AA8A00"),
    ("T1", "T1", "#E4002B"),
    ("DRX", "DRX", "#2563EB"),
    ("Fnatic", "FNC", "#FF5900"),
    ("Team Heretics", "TH", "#F59E0B"),
    ("G2 Esports", "G2", "#E11D48"),
];

const LOL_TEAM_COLORS: &[(&str, &str)] = &[
    ("T1", "#E4002B"),
    ("GEN", "#AA8A00"),
    ("HLE", "#FF6B00"),
    ("DK", "#00D4B5"),
    ("KT", "#EF4444"),
    ("BLG", "#38BDF8"),
    ("TES", "#EF4444"),
    ("AL", "#F97316"),
    ("JDG", "#DC2626"),
    ("WBG", "#E11D48"),
    ("IG", "#CBD5E1"),
    ("EDG", "#94A3B8"),
    ("LNG", "#3B82F6"),
    ("NIP", "#C8FF00"),
    ("G2", "#E11D48"),
    ("FNC", "#FF5900"),
    ("CFO", "#F59E0B"),
];

fn lookup_pair(table: &[(&str, &str, &str)], name: &str, fallback_color: &str) -> (String, String) {
    let clean = name.trim();
    for &(k, cn, color) in table {
        if k == clean {
            return (cn.to_string(), color.to_string());
        }
    }
    let low = clean.to_lowercase();
    for &(k, cn, color) in table {
        let kl = k.to_lowercase();
        if low.contains(&kl) || kl.contains(&low) {
            return (cn.to_string(), color.to_string());
        }
    }
    (clean.to_string(), fallback_color.to_string())
}

pub fn translate_f1_team(name: &str) -> (String, String) {
    lookup_pair(F1_TEAMS, name, "#64748B")
}

pub fn translate_f1_driver(given: &str, family: &str) -> String {
    for &(k, cn) in F1_DRIVERS {
        if k == family {
            return cn.to_string();
        }
    }
    format!("{given} {family}").trim().to_string()
}

pub fn translate_f1_race(race_name: &str) -> String {
    for &(k, cn) in F1_RACES {
        if k == race_name {
            return cn.to_string();
        }
    }
    race_name.to_string()
}

pub fn translate_nba_team(name: &str) -> (String, String) {
    lookup_pair(NBA_TEAMS, name, "#3B82F6")
}

pub fn translate_ucl_club(name: &str) -> (String, String) {
    lookup_pair(UCL_CLUBS, name, "#3B82F6")
}

pub fn translate_vct_team(name: &str) -> (String, String) {
    lookup_pair(VCT_TEAM_COLORS, name, "#FF4655")
}

pub fn translate_lol_role(role: &str) -> &'static str {
    match role.to_lowercase().as_str() {
        "top" => "上单",
        "jungle" => "打野",
        "mid" => "中单",
        "bottom" => "下路",
        "support" => "辅助",
        _ => "选手",
    }
}

pub fn lol_team_color(code: &str, fallback: &str) -> String {
    for &(k, color) in LOL_TEAM_COLORS {
        if k == code {
            return color.to_string();
        }
    }
    fallback.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_core_teams_and_drivers() {
        assert_eq!(translate_f1_team("Red Bull Racing"), ("红牛".into(), "#3671C6".into()));
        assert_eq!(translate_f1_driver("Max", "Verstappen"), "维斯塔潘");
        assert_eq!(translate_nba_team("Los Angeles Lakers").0, "湖人");
        assert_eq!(translate_ucl_club("Arsenal").0, "阿森纳");
        assert_eq!(translate_vct_team("EDward Gaming").0, "EDG · 爱德华电竞");
    }
}
