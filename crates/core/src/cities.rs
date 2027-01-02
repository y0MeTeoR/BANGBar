//! Cities and the time zone Windows has for each, so that the clock of another place needs no network. A zone that only newer
//! versions of Windows know is followed by the one it came from.
use crate::daily::Place;
use crate::search::plain;

/// The zone, and its cities: names in several languages are parted by `=`, the English one first.
const ZONES: &[(&str, &str)] = &[
    ("Hawaiian Standard Time", "Honolulu"),
    ("Alaskan Standard Time", "Anchorage"),
    ("Pacific Standard Time", "Los Angeles,San Francisco,Seattle,San Diego,Las Vegas,Portland,Sacramento"),
    ("British Columbia Standard Time;Pacific Standard Time", "Vancouver"),
    ("Pacific Standard Time (Mexico)", "Tijuana"),
    ("US Mountain Standard Time", "Phoenix"),
    ("Mountain Standard Time", "Denver,Salt Lake City"),
    ("Alberta Standard Time;Mountain Standard Time", "Calgary,Edmonton"),
    ("Central Standard Time", "Chicago,Houston,Dallas,Austin,New Orleans=La Nouvelle-Orléans,Minneapolis,Nashville"),
    ("Manitoba Standard Time;Central Standard Time", "Winnipeg"),
    ("Canada Central Standard Time", "Regina"),
    ("Central Standard Time (Mexico)", "Mexico City=Mexico=Ciudad de México=Mexiko-Stadt=Città del Messico,Guadalajara,Monterrey"),
    ("Central America Standard Time", "Guatemala City=Guatemala,San José,San Salvador,Managua"),
    ("Eastern Standard Time (Mexico)", "Cancún=Cancun"),
    ("Eastern Standard Time", "New York=Nueva York=Nowy Jork=Нью-Йорк=ニューヨーク=纽约,Washington=Waszyngton=Вашингтон,Boston,Miami,Atlanta,Philadelphia=Philadelphie=Filadelfia,Detroit,Toronto=Торонто,Montreal=Montréal,Ottawa,Quebec City=Québec"),
    ("Cuba Standard Time", "Havana=La Havane=La Habana=Havanna=L'Avana"),
    ("Haiti Standard Time", "Port-au-Prince"),
    ("SA Pacific Standard Time", "Bogotá=Bogota,Lima,Quito,Panama City=Panama=Ciudad de Panamá,Kingston"),
    ("Venezuela Standard Time", "Caracas"),
    ("SA Western Standard Time", "San Juan,Santo Domingo=Saint-Domingue,La Paz,Fort-de-France,Pointe-à-Pitre,Manaus"),
    ("Atlantic Standard Time", "Halifax"),
    ("Pacific SA Standard Time", "Santiago=Santiago de Chile"),
    ("Newfoundland Standard Time", "St. John's"),
    ("E. South America Standard Time", "São Paulo=Sao Paulo=Сан-Паулу,Rio de Janeiro=Rio,Brasília=Brasilia"),
    ("Argentina Standard Time", "Buenos Aires"),
    ("SA Eastern Standard Time", "Cayenne,Fortaleza,Recife"),
    ("Montevideo Standard Time", "Montevideo"),
    ("Paraguay Standard Time", "Asunción=Asuncion"),
    ("Saint Pierre Standard Time", "Saint-Pierre"),
    ("Azores Standard Time", "Ponta Delgada"),
    ("Cape Verde Standard Time", "Praia"),
    ("UTC", "UTC"),
    ("GMT Standard Time", "London=Londres=Londyn=Londra=Londen=Лондон=ロンドン=伦敦,Dublin,Edinburgh=Édimbourg=Edimburgo=Edynburg,Manchester,Lisbon=Lisbonne=Lisboa=Lissabon=Lizbona=Lisbona,Porto"),
    ("Greenwich Standard Time", "Reykjavik=Reykjavík,Dakar,Abidjan,Accra,Bamako"),
    ("Morocco Standard Time", "Casablanca,Rabat,Marrakesh=Marrakech"),
    ("W. Central Africa Standard Time", "Algiers=Alger=Argel=Algier=Algeri,Tunis=Túnez=Tunisi,Lagos,Kinshasa,Douala,Libreville"),
    ("Romance Standard Time", "Paris=Parigi=París=Paryż=Parijs=Париж=パリ=巴黎,Lyon,Marseille,Brussels=Bruxelles=Brüssel=Bruselas=Bruksela=Brussel,Madrid=Мадрид,Barcelona=Barcelone,Copenhagen=Copenhague=Kopenhagen=København=Kopenhaga"),
    ("W. Europe Standard Time", "Berlin=Берлин,Munich=München=Monaco di Baviera=Monachium,Frankfurt=Francfort,Hamburg=Hambourg,Cologne=Köln=Colonia,Amsterdam,Rome=Roma=Rom=Rzym=Рим,Milan=Milano=Mailand=Mediolan,Vienna=Vienne=Wien=Viena=Wiedeń,Zurich=Zürich,Geneva=Genève=Genf=Ginevra=Ginebra=Genewa,Bern=Berne,Luxembourg=Luxemburg,Monaco,Stockholm=Sztokholm,Oslo"),
    ("Central Europe Standard Time", "Prague=Praha=Prag=Praga,Budapest=Budapeszt,Bratislava,Ljubljana,Belgrade=Beograd=Belgrad=Belgrado,Tirana"),
    ("Central European Standard Time", "Warsaw=Warszawa=Varsovie=Warschau=Varsovia=Varsavia=Варшава,Kraków=Krakow=Cracovie=Krakau,Zagreb,Sarajevo,Skopje"),
    ("GTB Standard Time", "Athens=Athènes=Athen=Atenas=Atene=Ateny=Αθήνα,Bucharest=Bucarest=București=Bukarest"),
    ("FLE Standard Time", "Helsinki,Kyiv=Kiev=Kiew=Kijów=Київ=Киев,Riga,Tallinn,Vilnius=Wilno,Sofia=София"),
    ("E. Europe Standard Time", "Chișinău=Chisinau"),
    ("Kaliningrad Standard Time", "Kaliningrad=Калининград"),
    ("Middle East Standard Time", "Beirut=Beyrouth"),
    ("Israel Standard Time", "Tel Aviv,Jerusalem=Jérusalem"),
    ("Egypt Standard Time", "Cairo=Le Caire=Kairo=El Cairo=القاهرة"),
    ("Libya Standard Time", "Tripoli"),
    ("South Africa Standard Time", "Johannesburg,Cape Town=Le Cap=Kapstadt=Ciudad del Cabo,Pretoria,Harare,Kigali,Lubumbashi"),
    ("Jordan Standard Time", "Amman"),
    ("Syria Standard Time", "Damascus=Damas=Damaskus"),
    ("Arabic Standard Time", "Baghdad=Bagdad"),
    ("Arab Standard Time", "Riyadh=Riyad=Riad=الرياض,Kuwait City=Koweït,Doha,Jeddah=Djeddah"),
    ("Turkey Standard Time", "Istanbul=İstanbul=Стамбул,Ankara"),
    ("Belarus Standard Time", "Minsk=Минск"),
    ("Russian Standard Time", "Moscow=Moscou=Moskau=Moscú=Mosca=Moskwa=Москва,Saint Petersburg=Saint-Pétersbourg=Sankt Petersburg=Санкт-Петербург"),
    ("E. Africa Standard Time", "Nairobi,Addis Ababa=Addis-Abeba,Antananarivo=Tananarive,Djibouti,Mayotte"),
    ("Iran Standard Time", "Tehran=Téhéran=Teheran=تهران"),
    ("Arabian Standard Time", "Dubai=Dubaï=Дубай=دبي,Abu Dhabi=Abou Dabi,Muscat=Mascate"),
    ("Azerbaijan Standard Time", "Baku=Bakou"),
    ("Georgian Standard Time", "Tbilisi=Tbilissi"),
    ("Caucasus Standard Time", "Yerevan=Erevan"),
    ("Mauritius Standard Time", "Port Louis,Saint-Denis=La Réunion"),
    ("Afghanistan Standard Time", "Kabul=Kaboul"),
    ("Pakistan Standard Time", "Karachi,Lahore,Islamabad"),
    ("West Asia Standard Time", "Tashkent=Tachkent=Taschkent"),
    ("Qyzylorda Standard Time", "Almaty=Алматы,Astana=Астана"),
    ("Ekaterinburg Standard Time", "Yekaterinburg=Iekaterinbourg=Екатеринбург"),
    ("India Standard Time", "Mumbai=Bombay=मुंबई,Delhi=New Delhi=दिल्ली,Bangalore=Bengaluru,Kolkata=Calcutta,Chennai,Hyderabad"),
    ("Sri Lanka Standard Time", "Colombo"),
    ("Nepal Standard Time", "Kathmandu=Katmandou=Katmandu"),
    ("Bangladesh Standard Time", "Dhaka=ঢাকা"),
    ("Myanmar Standard Time", "Yangon=Rangoun"),
    ("SE Asia Standard Time", "Bangkok=กรุงเทพ,Hanoi=Hanoï=Hà Nội,Ho Chi Minh City=Hô Chi Minh-Ville=Saigon=Saïgon,Jakarta=Djakarta,Phnom Penh"),
    ("N. Central Asia Standard Time", "Novosibirsk=Novossibirsk=Новосибирск"),
    ("China Standard Time", "Beijing=Pékin=Peking=Pekín=Pechino=Pekin=Пекин=北京,Shanghai=上海,Shenzhen=深圳,Guangzhou=Canton=广州,Hong Kong=香港,Macau=Macao"),
    ("Singapore Standard Time", "Singapore=Singapour=Singapur=Singapura,Kuala Lumpur,Manila=Manille"),
    ("Taipei Standard Time", "Taipei=台北"),
    ("W. Australia Standard Time", "Perth"),
    ("Tokyo Standard Time", "Tokyo=Tokio=Токио=東京=东京,Osaka=大阪,Kyoto=京都,Sapporo"),
    ("Korea Standard Time", "Seoul=Séoul=Seúl=Seul=Сеул=서울,Busan"),
    ("Cen. Australia Standard Time", "Adelaide=Adélaïde"),
    ("E. Australia Standard Time", "Brisbane"),
    ("AUS Eastern Standard Time", "Sydney=Сидней,Melbourne,Canberra"),
    ("Tasmania Standard Time", "Hobart"),
    ("Vladivostok Standard Time", "Vladivostok=Владивосток"),
    ("Central Pacific Standard Time", "Nouméa=Noumea"),
    ("Hawaiian Standard Time", "Papeete=Tahiti"),
    ("New Zealand Standard Time", "Auckland,Wellington"),
    ("Fiji Standard Time", "Suva"),
];

/// The cities that begin with what was typed, or have a word that does; the closest first. Each goes by the name that fits.
pub fn find(typed: &str) -> Vec<Place> {
    let q = plain(typed.trim());
    if q.is_empty() {
        return vec![];
    }
    let mut all: Vec<(u8, usize, Place)> = vec![];
    for (zone, cities) in ZONES {
        for city in cities.split(',') {
            let fits = |name: &str| {
                let n = plain(name);
                let rank = if n == q {
                    0
                } else if n.starts_with(&q) {
                    1
                } else if n.split([' ', '-']).any(|w| w.starts_with(&q)) {
                    2
                } else {
                    return None;
                };
                Some((rank, n.len()))
            };
            if let Some(((rank, len), name)) = city.split('=').filter_map(|n| Some((fits(n)?, n))).min_by_key(|x| x.0) {
                all.push((rank, len, Place { name: name.into(), zone: zone.to_string() }));
            }
        }
    }
    all.sort_by_key(|x| (x.0, x.1));
    all.into_iter().map(|x| x.2).collect()
}
/// The zones to try for a place, the right one first.
pub fn zones(p: &Place) -> impl Iterator<Item = &str> {
    p.zone.split(';')
}
/// Every zone in the list, to see whether Windows knows them.
pub fn all_zones() -> impl Iterator<Item = &'static str> {
    ZONES.iter().map(|z| z.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn first(typed: &str) -> Option<(String, String)> {
        find(typed).into_iter().next().map(|p| (p.name, p.zone))
    }
    #[test]
    fn a_city_is_found_by_its_name_in_other_languages() {
        for (typed, name, zone) in [
            ("tok", "Tokyo", "Tokyo Standard Time"),
            ("londres", "Londres", "GMT Standard Time"),
            ("new y", "New York", "Eastern Standard Time"),
            ("york", "New York", "Eastern Standard Time"),
            ("montreal", "Montreal", "Eastern Standard Time"),
            ("Pékin", "Pékin", "China Standard Time"),
            ("東京", "東京", "Tokyo Standard Time"),
            ("dubai", "Dubai", "Arabian Standard Time"),
        ] {
            assert_eq!(first(typed), Some((name.into(), zone.into())), "{typed}");
        }
        assert!(find("").is_empty() && find("xyzzy").is_empty());
    }
    #[test]
    fn no_city_is_there_twice() {
        let mut seen = std::collections::HashSet::new();
        for city in ZONES.iter().flat_map(|z| z.1.split(',')) {
            assert!(seen.insert(city.split('=').next()), "{city}");
        }
    }
}
