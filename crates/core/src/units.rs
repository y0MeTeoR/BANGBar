//! The converter: `10 km in miles`, `30 °C`, `2 tasses en ml`. Money is not among the units: its rates would have to come
//! from the network, and this works without.
use crate::i18n::without_accents;
use crate::quickadd::narrow;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Length,
    Weight,
    Heat,
    Volume,
    Area,
    Speed,
    Time,
    Data,
    Energy,
    Power,
    Pressure,
    Angle,
}

#[derive(Debug)]
pub struct Unit {
    pub kind: Kind,
    /// How it is written.
    pub sign: &'static str,
    /// What else people call it, small and without accents, parted by commas.
    names: &'static str,
    /// So many of the basic unit of its kind are one of it, and where its zero is.
    factor: f64,
    zero: f64,
    /// What it becomes when nobody says into what.
    other: &'static str,
}
const fn u(kind: Kind, sign: &'static str, names: &'static str, factor: f64, other: &'static str) -> Unit {
    Unit { kind, sign, names, factor, zero: 0.0, other }
}

use Kind::*;
/// The signs are unique.
pub static UNITS: &[Unit] = &[
    u(Length, "km", "kilometer,kilometers,kilometre,kilometres,kilometro,kilometros,chilometro,chilometri,quilometro,quilometros,kilometr,kilometry,kilometrow,км", 1000.0, "mi"),
    u(Length, "m", "meter,meters,metre,metres,metro,metros,metri,metr,metry,metrow,м", 1.0, "ft"),
    u(Length, "cm", "centimeter,centimeters,centimetre,centimetres,zentimeter,centimetro,centimetros,centimetri,centymetr,centymetry,centymetrow,см", 0.01, "in"),
    u(Length, "mm", "millimeter,millimeters,millimetre,millimetres,milimetro,milimetros,millimetro,millimetri,milimetr,milimetry,milimetrow,мм", 0.001, "in"),
    u(Length, "µm", "um,micron,microns,micrometer,micrometers,micrometre,micrometres,mikrometer", 1e-6, "mm"),
    u(Length, "mi", "mile,miles,meile,meilen,milla,millas,miglio,miglia,milha,milhas,mila,mil,миль,мили,миля", 1609.344, "km"),
    u(Length, "yd", "yard,yards,verge,verges,yarda,yardas,iarda,iarde,jarda,jardas,jard,jardy,jardow", 0.9144, "m"),
    u(Length, "ft", "foot,feet,pied,pieds,fuss,fus,pie,pies,piede,piedi,pe,pes,stopa,stopy,stop,',фут,фута,футов", 0.3048, "m"),
    u(Length, "in", "inch,inches,pouce,pouces,zoll,pulgada,pulgadas,pollice,pollici,polegada,polegadas,cal,cale,cali,\",дюйм,дюйма,дюймов", 0.0254, "cm"),
    u(Length, "nmi", "nautical mile,nautical miles,mille marin,milles marins,mille nautique,milles nautiques,seemeile,seemeilen", 1852.0, "km"),
    u(Length, "ly", "light year,light years,annee lumiere,annees lumiere,annee-lumiere,annees-lumiere,lichtjahr,lichtjahre", 9_460_730_472_580_800.0, "km"),
    u(Weight, "kg", "kilo,kilos,kilogram,kilograms,kilogramme,kilogrammes,kilogramm,kilogramo,kilogramos,chilo,chili,chilogrammo,chilogrammi,quilo,quilos,quilograma,quilogramas,kilogramy,kilogramow,кг", 1000.0, "lb"),
    u(Weight, "g", "gr,gram,grams,gramme,grammes,gramm,gramo,gramos,grammo,grammi,grama,gramas,gramy,gramow,г", 1.0, "oz"),
    u(Weight, "mg", "milligram,milligrams,milligramme,milligrammes,milligramm,miligramo,miligramos,milligrammo,milligrammi,miligrama,miligramas,miligram,miligramy,miligramow,мг", 0.001, "g"),
    u(Weight, "t", "tonne,tonnes,metric ton,metric tons,tonelada,toneladas,tonnellata,tonnellate,tona,tony,т", 1e6, "lb"),
    u(Weight, "lb", "lbs,pound,pounds,livre,livres,pfund,libra,libras,libbra,libbre,funt,funty,funtow,фунт,фунта,фунтов", 453.59237, "kg"),
    u(Weight, "oz", "ounce,ounces,once,onces,unze,unzen,onza,onzas,oncia,onca,oncas,uncja,uncje,uncji,унция,унции,унций", 28.349523125, "g"),
    u(Weight, "st", "stone,stones", 6350.29318, "kg"),
    Unit { kind: Heat, sign: "°C", names: "c,celsius,centigrade,degc,degre,degres,degres celsius,degre celsius,degrees celsius,grad celsius,grad,ºc", factor: 1.0, zero: 273.15, other: "°F" },
    Unit { kind: Heat, sign: "°F", names: "f,fahrenheit,degf,degres fahrenheit,degrees fahrenheit,grad fahrenheit,ºf", factor: 5.0 / 9.0, zero: 459.67 * 5.0 / 9.0, other: "°C" },
    Unit { kind: Heat, sign: "K", names: "kelvin,kelvins", factor: 1.0, zero: 0.0, other: "°C" },
    u(Volume, "l", "liter,liters,litre,litres,litro,litros,litri,litr,litry,litrow,л", 1.0, "gal"),
    u(Volume, "dl", "deciliter,deciliters,decilitre,decilitres,deziliter,decilitro,decilitros,decilitri", 0.1, "ml"),
    u(Volume, "cl", "centiliter,centiliters,centilitre,centilitres,zentiliter,centilitro,centilitros,centilitri", 0.01, "fl oz"),
    u(Volume, "ml", "milliliter,milliliters,millilitre,millilitres,mililitro,mililitros,millilitro,millilitri,mililitr,mililitry,mililitrow,мл", 0.001, "fl oz"),
    u(Volume, "m³", "m3,cubic meter,cubic meters,cubic metre,cubic metres,metre cube,metres cubes,kubikmeter,metro cubico,metros cubicos,metri cubi", 1000.0, "l"),
    u(Volume, "gal", "gallon,gallons,us gallon,us gallons,gallone,gallonen,galon,galones,gallone,galloni,galao,galoes,galony,galonow", 3.785411784, "l"),
    u(Volume, "gal UK", "uk gallon,uk gallons,imperial gallon,imperial gallons,gallon uk,gallons uk", 4.54609, "l"),
    u(Volume, "pt", "pint,pints,pinte,pintes,pinta,pintas", 0.473176473, "ml"),
    u(Volume, "cup", "cups,tasse,tasses,tassen,taza,tazas,tazza,tazze,xicara,xicaras", 0.2365882365, "ml"),
    u(Volume, "fl oz", "floz,fluid ounce,fluid ounces,once liquide,onces liquides", 0.0295735295625, "ml"),
    u(Volume, "tbsp", "tablespoon,tablespoons,cuillere a soupe,cuilleres a soupe,c. a soupe,cas,essloffel,el", 0.01478676478125, "ml"),
    u(Volume, "tsp", "teaspoon,teaspoons,cuillere a cafe,cuilleres a cafe,c. a cafe,cac,teeloffel,tl", 0.00492892159375, "ml"),
    u(Area, "m²", "m2,sqm,square meter,square meters,square metre,square metres,metre carre,metres carres,quadratmeter,qm,metro cuadrado,metros cuadrados,metro quadrato,metri quadrati,mq,metro quadrado,metros quadrados", 1.0, "ft²"),
    u(Area, "km²", "km2,square kilometer,square kilometers,square kilometre,square kilometres,kilometre carre,kilometres carres,quadratkilometer", 1e6, "mi²"),
    u(Area, "cm²", "cm2,square centimeter,square centimeters,centimetre carre,centimetres carres,quadratzentimeter", 1e-4, "in²"),
    u(Area, "ha", "hectare,hectares,hektar,hectarea,hectareas,ettaro,ettari,hektary,hektarow", 10_000.0, "ac"),
    u(Area, "ac", "acre,acres,akr,akry,akrow", 4046.8564224, "ha"),
    u(Area, "ft²", "ft2,sqft,sq ft,square foot,square feet,pied carre,pieds carres,quadratfuss,quadratfus", 0.09290304, "m²"),
    u(Area, "in²", "in2,sq in,square inch,square inches,pouce carre,pouces carres,quadratzoll", 0.00064516, "cm²"),
    u(Area, "mi²", "mi2,sq mi,square mile,square miles,mille carre,milles carres,quadratmeile", 2_589_988.110336, "km²"),
    u(Speed, "km/h", "kmh,kph,kmph,km h,kilometers per hour,kilometres par heure,kilometre heure,kilometres heure,км/ч", 1.0 / 3.6, "mph"),
    u(Speed, "mph", "mi/h,miles per hour,miles par heure", 0.44704, "km/h"),
    u(Speed, "m/s", "mps,meters per second,metres per second,metres par seconde,м/с", 1.0, "km/h"),
    u(Speed, "kn", "kt,kts,knot,knots,noeud,noeuds,nœud,nœuds,knoten,nudo,nudos,nodo,nodi", 1852.0 / 3600.0, "km/h"),
    u(Time, "s", "sec,secs,second,seconds,seconde,secondes,sekunde,sekunden,segundo,segundos,secondo,secondi,sekunda,sekundy,sekund", 1.0, "min"),
    u(Time, "min", "mins,minute,minutes,minuten,minuto,minutos,minuti,minuta,minuty,minut", 60.0, "h"),
    u(Time, "h", "hr,hrs,hour,hours,heure,heures,stunde,stunden,std,hora,horas,ora,ore,godzina,godziny,godzin", 3600.0, "min"),
    u(Time, "d", "day,days,jour,jours,tag,tage,dia,dias,giorno,giorni,dzien,dni", 86_400.0, "h"),
    u(Time, "wk", "week,weeks,semaine,semaines,woche,wochen,semana,semanas,settimana,settimane,tydzien,tygodnie,tygodni", 604_800.0, "d"),
    u(Data, "B", "byte,bytes,octet,octets,o", 1.0, "KB"),
    u(Data, "KB", "ko,kilobyte,kilobytes,kilooctet,kilooctets", 1e3, "MB"),
    u(Data, "MB", "mo,megabyte,megabytes,megaoctet,megaoctets", 1e6, "GB"),
    u(Data, "GB", "go,gigabyte,gigabytes,gigaoctet,gigaoctets", 1e9, "GiB"),
    u(Data, "TB", "to,terabyte,terabytes,teraoctet,teraoctets", 1e12, "TiB"),
    u(Data, "KiB", "kio,kibibyte,kibibytes", 1024.0, "KB"),
    u(Data, "MiB", "mio,mebibyte,mebibytes", 1_048_576.0, "MB"),
    u(Data, "GiB", "gio,gibibyte,gibibytes", 1_073_741_824.0, "GB"),
    u(Data, "TiB", "tio,tebibyte,tebibytes", 1_099_511_627_776.0, "TB"),
    u(Data, "Mbit", "megabit,megabits", 125_000.0, "MB"),
    u(Data, "Gbit", "gigabit,gigabits", 125_000_000.0, "MB"),
    u(Energy, "kJ", "kilojoule,kilojoules", 1000.0, "kcal"),
    u(Energy, "J", "joule,joules", 1.0, "kcal"),
    u(Energy, "kcal", "calorie,calories,kilocalorie,kilocalories,kalorie,kalorien,kilokalorie,kilokalorien,caloria,calorias,calorie,kaloria,kalorii", 4184.0, "kJ"),
    u(Energy, "kWh", "kilowatt hour,kilowatt hours,kilowattheure,kilowattheures,kilowattstunde,kilowattstunden", 3.6e6, "kJ"),
    u(Energy, "Wh", "watt hour,watt hours,wattheure,wattheures,wattstunde,wattstunden", 3600.0, "kJ"),
    u(Power, "W", "watt,watts", 1.0, "hp"),
    u(Power, "kW", "kilowatt,kilowatts", 1000.0, "hp"),
    u(Power, "hp", "horsepower,cheval vapeur", 745.6998715822702, "kW"),
    u(Power, "PS", "ch,cv,chevaux,cheval,pferdestarke,pferdestarken", 735.49875, "kW"),
    u(Pressure, "bar", "bars", 100_000.0, "psi"),
    u(Pressure, "psi", "pounds per square inch", 6894.757293168361, "bar"),
    u(Pressure, "hPa", "hectopascal,hectopascals,mbar,millibar,millibars", 100.0, "psi"),
    u(Pressure, "kPa", "kilopascal,kilopascals", 1000.0, "psi"),
    u(Pressure, "Pa", "pascal,pascals", 1.0, "hPa"),
    u(Pressure, "atm", "atmosphere,atmospheres,atmosphare,atmospharen", 101_325.0, "bar"),
    u(Angle, "°", "deg,degree,degrees", 1.0, "rad"),
    u(Angle, "rad", "radian,radians,radiant,radiani,radianes", 180.0 / std::f64::consts::PI, "°"),
];

/// Words between the two units.
const INTO: &[&str] = &["in", "to", "into", "as", "en", "vers", "nach", "zu", "a", "na", "w", "do", "em", "para", "->", "→", "=", "=>", "=?", "в", "di"];

fn find(words: &[&str]) -> Option<&'static Unit> {
    let typed = words.join(" ");
    if typed.is_empty() {
        return None;
    }
    // Written exactly so, capitals and all: `Mbit`, `MB`.
    if let Some(u) = UNITS.iter().find(|u| u.sign == typed) {
        return Some(u);
    }
    let low = without_accents(&typed.to_lowercase());
    UNITS.iter().find(|u| u.sign.to_lowercase() == low || u.names.split(',').any(|n| n == low))
}

#[derive(Clone, Copy, Debug)]
pub struct Ask {
    pub value: f64,
    pub from: &'static Unit,
    /// Into this one, if somebody said so.
    pub to: Option<&'static Unit>,
}
impl PartialEq for Unit {
    fn eq(&self, o: &Unit) -> bool {
        self.sign == o.sign
    }
}
impl Ask {
    pub fn turned(&self, to: &Unit) -> f64 {
        let v = ((self.value * self.from.factor + self.from.zero) - to.zero) / to.factor;
        // What is left of an exact zero or a whole number is noise.
        if self.from.kind == Heat && v.abs() < 1e-9 {
            0.0
        } else {
            v
        }
    }
    /// The unit that was asked for, or the one that suits best.
    pub fn best(&self) -> &'static Unit {
        self.to.or_else(|| UNITS.iter().find(|u| u.sign == self.from.other)).unwrap_or(self.from)
    }
    /// Everything it can be turned into, the best one first.
    pub fn all(&self) -> Vec<(&'static Unit, f64)> {
        let best = self.best();
        let rest = UNITS.iter().filter(|u| u.kind == self.from.kind && **u != *best && *u != self.from);
        std::iter::once(best).chain(rest).map(|u| (u, self.turned(u))).collect()
    }
}

/// `comma`, `points`: how numbers are written there, as in `calc::eval`.
pub fn read(text: &str, comma: bool, points: bool) -> Option<Ask> {
    let text = narrow(text.trim());
    let end = text.char_indices().find(|(i, c)| !(c.is_ascii_digit() || matches!(c, '.' | ',') || *i == 0 && matches!(c, '-' | '+' | '−'))).map(|x| x.0)?;
    let (mut number, mut rest) = text.split_at(end);
    // `10 000 km`: a space between thousands.
    let mut joined = String::new();
    while let Some(next) = rest.trim_start().get(..3).filter(|n| n.bytes().all(|b| b.is_ascii_digit()) && rest.starts_with(' ')) {
        let after = &rest.trim_start()[3..];
        if after.starts_with(|c: char| c.is_ascii_digit()) || number.contains(['.', ',']) {
            break;
        }
        joined = format!("{}{next}", if joined.is_empty() { number } else { &joined });
        (number, rest) = (number, after);
    }
    let number = if joined.is_empty() { number.to_string() } else { joined };
    let value = amount(&number, comma, points)?;
    let words: Vec<&str> = rest.split_whitespace().collect();
    if words.is_empty() || words.len() > 8 {
        return None;
    }
    if let Some(from) = find(&words) {
        return valid(Ask { value, from, to: None });
    }
    let with = |skip: usize| {
        (1..words.len()).find_map(|i| {
            if skip == 1 && !INTO.contains(&words[i].to_lowercase().as_str()) {
                return None;
            }
            let (from, to) = (find(&words[..i])?, find(words.get(i + skip..)?)?);
            (from.kind == to.kind && from != to).then_some((from, to))
        })
    };
    if let Some((from, to)) = with(1) {
        return valid(Ask { value, from, to: Some(to) });
    }
    // Still being written: `10 km in`. That could also mean inches, but `in miles` comes more often.
    let (last, before) = words.split_last()?;
    if let Some(from) = find(before).filter(|_| INTO.contains(&last.to_lowercase().as_str())) {
        return valid(Ask { value, from, to: None });
    }
    with(0).and_then(|(from, to)| valid(Ask { value, from, to: Some(to) }))
}
/// Nothing weighs less than nothing, and nothing is colder than can be.
fn valid(a: Ask) -> Option<Ask> {
    let base = a.value * a.from.factor + a.from.zero;
    (a.value.is_finite() && base.is_finite() && (base >= 0.0 || a.from.kind == Angle)).then_some(a)
}
fn amount(n: &str, comma: bool, points: bool) -> Option<f64> {
    let n = n.replace('−', "-");
    let groups = |sep: char| {
        let g: Vec<&str> = n.trim_start_matches(['-', '+']).split(sep).collect();
        g.len() > 1 && (1..=3).contains(&g[0].len()) && g[0] != "0" && g[1..].iter().all(|x| x.split(['.', ',']).next().is_some_and(|x| x.len() == 3))
    };
    let n = match (comma, points) {
        (false, _) if groups(',') => n.replace(',', ""),
        (true, true) if groups('.') => n.replace('.', "").replace(',', "."),
        _ => n.replace(',', "."),
    };
    n.parse().ok()
}

/// Short enough to read: six digits are more than anybody measures. Whole numbers stay whole.
pub fn show(v: f64, comma: bool) -> String {
    if v == 0.0 || !v.is_finite() {
        return "0".into();
    }
    let rounded = if v.abs() < 1e-6 {
        format!("{v:.5e}").parse().unwrap_or(v)
    } else {
        let digits = 6 - 1 - v.abs().log10().floor() as i32;
        if digits >= 0 {
            format!("{v:.*}", digits.min(15) as usize).parse().unwrap_or(v)
        } else {
            v.round()
        }
    };
    crate::calc::show(rounded, comma)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn said(text: &str) -> Option<String> {
        let a = read(text, false, false)?;
        Some(format!("{} {}", show(a.turned(a.best()), false), a.best().sign))
    }
    #[test]
    fn it_reads_what_people_write() {
        for (typed, is) in [
            ("10 km in miles", "6.21371 mi"),
            ("10km", "6.21371 mi"),
            ("10 kilomètres en miles", "6.21371 mi"),
            ("30 °C", "86 °F"),
            ("30°c", "86 °F"),
            ("-40 f to c", "-40 °C"),
            ("0 kelvin", "-273.15 °C"),
            ("5 in in cm", "12.7 cm"),
            ("5 in to cm", "12.7 cm"),
            ("5'", "1.524 m"),
            ("27\"", "68.58 cm"),
            ("1,500 m in km", "1.5 km"),
            ("10 000 m en km", "10 km"),
            ("1 000 000 m in km", "1000 km"),
            ("2 tasses en ml", "473.176 ml"),
            ("100 km/h", "62.1371 mph"),
            ("1 GB in MiB", "953.674 MiB"),
            ("100 Mbit to MB", "12.5 MB"),
            ("1.5 h to min", "90 min"),
            ("3 cuillères à soupe en ml", "44.3603 ml"),
            ("70 kg lbs", "154.324 lb"),
            ("12 Zoll in cm", "30.48 cm"),
            ("10 км", "6.21371 mi"),
            ("10 km in", "6.21371 mi"),
        ] {
            assert_eq!(said(typed).as_deref(), Some(is), "{typed}");
        }
    }
    #[test]
    fn the_region_decides_what_a_comma_is() {
        let v = |t: &str, comma, points| read(t, comma, points).map(|a| a.value);
        assert_eq!((v("1,5 km", true, false), v("1,500 km", false, false), v("1.500 km", true, true), v("1,5 km", false, false)), (Some(1.5), Some(1500.0), Some(1500.0), Some(1.5)));
        assert_eq!(v("1.500,25 km", true, true), Some(1500.25));
    }
    #[test]
    fn everything_else_is_left_alone() {
        for other in ["", "10", "km", "10 monkeys", "10 km in kg", "2+2", "7-zip", "10 km in the morning", "-5 kg", "-300 °C", "1.2.3 km", "3 friends", "5 é", "10 0é"] {
            assert!(read(other, false, false).is_none(), "{other}");
        }
    }
    #[test]
    fn every_unit_goes_there_and_back() {
        for (i, a) in UNITS.iter().enumerate() {
            assert!(!UNITS[..i].iter().any(|b| b.sign == a.sign), "{}", a.sign);
            assert!(UNITS.iter().any(|b| b.sign == a.other && b.kind == a.kind && b != a), "{} needs another one", a.sign);
            for b in UNITS.iter().filter(|b| b.kind == a.kind) {
                let there = Ask { value: 7.0, from: a, to: Some(b) };
                let back = Ask { value: there.turned(b), from: b, to: Some(a) }.turned(a);
                assert!((back - 7.0).abs() < 1e-6, "{} {}", a.sign, b.sign);
            }
        }
    }
    #[test]
    fn no_name_means_two_units() {
        let mut seen = std::collections::HashMap::new();
        for u in UNITS {
            for n in u.names.split(',') {
                assert_eq!(n, without_accents(&n.to_lowercase()), "{n} is never found");
                let was = seen.insert(n, u.sign);
                assert!(was.is_none_or(|w| w == u.sign), "{n}: {} and {}", was.unwrap(), u.sign);
            }
        }
    }
    #[test]
    fn all_of_a_kind_are_listed_with_the_best_one_first() {
        let all = read("1 km", false, false).unwrap().all();
        assert_eq!(all[0].0.sign, "mi");
        assert!(all.iter().all(|u| u.0.kind == Length && u.0.sign != "km"));
    }
    #[test]
    fn extreme_values_stay_finite_and_small_ones_are_not_zeroed() {
        assert!(read(&format!("{} deg", "9".repeat(310)), false, false).is_none());
        assert!(read(&format!("{} ly", "9".repeat(300)), false, false).is_none());
        assert_eq!(said("1 m in ly").as_deref(), Some("1.057e-16 ly"));
    }
}
