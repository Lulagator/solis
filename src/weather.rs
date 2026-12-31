//! Hava durumu, open-meteo.com'dan (anahtar istemez). İnternete yalnızca
//! kullanıcının yazdığı şehir adı ve o şehrin koordinatı gider.

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use serde::{Deserialize, Serialize};
use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_IMEASURE};
use windows::core::PCWSTR;

use crate::config::Units;
use crate::lang::tr;
use crate::calendar::Date;
use crate::http;
use crate::matching::one_line;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
    /// Aynı adlı şehirleri ayırt etmek için: il ve ülke.
    #[serde(default)]
    pub region: String,
}

/// Arayüzdeki simge numaraları.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sky {
    Clear = 0,
    Night = 1,
    Partly = 2,
    Cloudy = 3,
    Fog = 4,
    Rain = 5,
    Snow = 6,
    Storm = 7,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Day {
    pub date: Date,
    pub sky: Sky,
    pub high: f32,
    pub low: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hour {
    /// "14:00".
    pub time: String,
    pub sky: Sky,
    pub degrees: f32,
    /// Yağış ihtimali, yüzde.
    pub rain: i32,
}

/// Avrupa hava kalitesi endeksi ve başlıca kirleticiler (µg/m³).
#[derive(Clone, Debug, PartialEq)]
pub struct Air {
    pub index: i32,
    pub fine: f32,
    pub coarse: f32,
    pub ozone: f32,
}

impl Air {
    pub fn text(&self) -> &'static str {
        match self.index {
            ..=20 => tr("İyi"),
            21..=40 => tr("Makul"),
            41..=60 => tr("Orta"),
            61..=80 => tr("Kötü"),
            81..=100 => tr("Çok kötü"),
            _ => tr("Tehlikeli"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Forecast {
    /// °C.
    pub temperature: f32,
    pub feels_like: f32,
    pub sky: Sky,
    pub text: &'static str,
    pub days: Vec<Day>,
    pub hours: Vec<Hour>,
    pub humidity: i32,
    /// km/sa.
    pub wind: f32,
    pub wind_from: &'static str,
    pub uv: f32,
    /// Bugünün ve yarının gün doğumu ve batımı, gece yarısından beri dakika.
    pub sun: Vec<(u32, u32)>,
    /// Ayrı bir servisten gelir, alınamamış olabilir.
    pub air: Option<Air>,
}

/// Değerler hep °C ve km/sa olarak saklanır, gösterilirken çevrilir.
static IMPERIAL: AtomicBool = AtomicBool::new(false);

pub fn set_units(units: Units) {
    let imperial = match units {
        Units::System => region_is_imperial(),
        Units::Metric => false,
        Units::Imperial => true,
    };
    IMPERIAL.store(imperial, Ordering::Relaxed);
}

/// Windows'un bölge ayarındaki ölçü sistemi ABD'ninki mi?
fn region_is_imperial() -> bool {
    let mut system = [0u16; 2];
    let read = unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_IMEASURE, Some(&mut system)) };
    read > 0 && system[0] == '1' as u16
}

pub fn degrees(celsius: f32) -> String {
    degrees_in(celsius, IMPERIAL.load(Ordering::Relaxed))
}

fn degrees_in(celsius: f32, imperial: bool) -> String {
    let value = if imperial { celsius * 1.8 + 32.0 } else { celsius };
    format!("{}°", value.round() as i32)
}

/// Rüzgarın hızı ve mil mi olduğu.
pub fn wind(kilometres: f32) -> (i32, bool) {
    let imperial = IMPERIAL.load(Ordering::Relaxed);
    (speed(kilometres, imperial), imperial)
}

fn speed(kilometres: f32, imperial: bool) -> i32 {
    (if imperial { kilometres / 1.609_344 } else { kilometres }).round() as i32
}

type Done<T> = Box<dyn FnOnce(Result<T, String>) + Send>;

/// `done` ayrı iş parçacığında çağrılır.
pub fn find_places(name: &str, done: Done<Vec<Place>>) {
    let path = format!("/v1/search?name={}&count=4&language={}", http::encode(name.trim()), geocoder_language());
    thread::spawn(move || done(http::get("geocoding-api.open-meteo.com", &path).and_then(|body| parse_places(&body))));
}

pub fn fetch(place: &Place, done: Done<Forecast>) {
    let path = format!(
        "/v1/forecast?latitude={:.2}&longitude={:.2}\
         &current=temperature_2m,apparent_temperature,weather_code,is_day,relative_humidity_2m,wind_speed_10m,wind_direction_10m\
         &hourly=temperature_2m,precipitation_probability,weather_code,is_day&forecast_hours=12\
         &daily=weather_code,temperature_2m_max,temperature_2m_min,sunrise,sunset,uv_index_max&timezone=auto&forecast_days=5",
        place.latitude, place.longitude
    );
    let air = format!(
        "/v1/air-quality?latitude={:.2}&longitude={:.2}&current=european_aqi,pm2_5,pm10,ozone",
        place.latitude, place.longitude
    );
    thread::spawn(move || {
        let forecast = http::get("api.open-meteo.com", &path).and_then(|body| parse_forecast(&body)).map(|forecast| {
            let air = http::get("air-quality-api.open-meteo.com", &air).and_then(|body| parse_air(&body));
            Forecast { air: air.inspect_err(|e| crate::log(&format!("hava kalitesi alınamadı: {e}"))).ok(), ..forecast }
        });
        done(forecast);
    });
}

fn parse_places(body: &str) -> Result<Vec<Place>, String> {
    #[derive(Deserialize)]
    struct Answer {
        #[serde(default)]
        results: Vec<Found>,
    }
    #[derive(Deserialize)]
    struct Found {
        name: String,
        latitude: f64,
        longitude: f64,
        admin1: Option<String>,
        country: Option<String>,
    }
    let answer: Answer = serde_json::from_str(body).map_err(|e| e.to_string())?;
    Ok(answer
        .results
        .into_iter()
        .map(|f| Place {
            region: [f.admin1.filter(|a| *a != f.name), f.country].into_iter().flatten().map(|part| one_line(&part)).collect::<Vec<_>>().join(", "),
            name: one_line(&f.name),
            latitude: f.latitude,
            longitude: f.longitude,
        })
        .collect())
}

fn parse_air(body: &str) -> Result<Air, String> {
    #[derive(Deserialize)]
    struct Answer {
        current: Current,
    }
    #[derive(Deserialize)]
    struct Current {
        european_aqi: f32,
        #[serde(default)]
        pm2_5: Option<f32>,
        #[serde(default)]
        pm10: Option<f32>,
        #[serde(default)]
        ozone: Option<f32>,
    }
    let Answer { current: c } = serde_json::from_str(body).map_err(|e| e.to_string())?;
    Ok(Air {
        index: c.european_aqi.round() as i32,
        fine: c.pm2_5.unwrap_or(0.0),
        coarse: c.pm10.unwrap_or(0.0),
        ozone: c.ozone.unwrap_or(0.0),
    })
}

/// "2026-12-24T07:09" biçimindeki zamanın gün içindeki dakikası.
fn minutes(time: &str) -> Option<u32> {
    let (hour, minute) = time.split_once('T')?.1.split_once(':')?;
    Some(hour.parse::<u32>().ok()? * 60 + minute.parse::<u32>().ok()?)
}

/// Yer adlarını bu dillerde bilir, ötekilerde İngilizcesi gelir.
fn geocoder_language() -> &'static str {
    Some(crate::lang::code()).filter(|code| ["tr", "en", "de", "es", "fr", "pt", "ru", "it", "hi"].contains(code)).unwrap_or("en")
}

/// Rüzgarın estiği yön.
fn compass(degrees: f32) -> &'static str {
    use crate::config::Language::*;
    let names = match crate::lang::current() {
        Turkish => ["K", "KD", "D", "GD", "G", "GB", "B", "KB"],
        German => ["N", "NO", "O", "SO", "S", "SW", "W", "NW"],
        Spanish | Portuguese | French => ["N", "NE", "E", "SE", "S", "SO", "O", "NO"],
        Russian => ["С", "СВ", "В", "ЮВ", "Ю", "ЮЗ", "З", "СЗ"],
        Persian => ["شمال", "شمال شرقی", "شرق", "جنوب شرقی", "جنوب", "جنوب غربی", "غرب", "شمال غربی"],
        Arabic => ["شمال", "شمال شرق", "شرق", "جنوب شرق", "جنوب", "جنوب غرب", "غرب", "شمال غرب"],
        Chinese => ["北", "东北", "东", "东南", "南", "西南", "西", "西北"],
        Korean => ["북", "북동", "동", "남동", "남", "남서", "서", "북서"],
        English => ["N", "NE", "E", "SE", "S", "SW", "W", "NW"],
        other => return crate::spoken::compass(other, ((degrees / 45.0).round() as i32).rem_euclid(8) as usize),
    };
    names[((degrees / 45.0).round() as i32).rem_euclid(8) as usize]
}

fn parse_forecast(body: &str) -> Result<Forecast, String> {
    #[derive(Deserialize)]
    struct Answer {
        current: Current,
        daily: Daily,
        #[serde(default)]
        hourly: Hourly,
    }
    #[derive(Default, Deserialize)]
    struct Hourly {
        time: Vec<String>,
        temperature_2m: Vec<Option<f32>>,
        precipitation_probability: Vec<Option<f32>>,
        weather_code: Vec<Option<u32>>,
        is_day: Vec<Option<u8>>,
    }
    #[derive(Deserialize)]
    struct Current {
        temperature_2m: f32,
        apparent_temperature: f32,
        weather_code: u32,
        is_day: u8,
        #[serde(default)]
        relative_humidity_2m: f32,
        #[serde(default)]
        wind_speed_10m: f32,
        #[serde(default)]
        wind_direction_10m: f32,
    }
    #[derive(Deserialize)]
    struct Daily {
        time: Vec<String>,
        weather_code: Vec<u32>,
        temperature_2m_max: Vec<f32>,
        temperature_2m_min: Vec<f32>,
        #[serde(default)]
        sunrise: Vec<String>,
        #[serde(default)]
        sunset: Vec<String>,
        #[serde(default)]
        uv_index_max: Vec<Option<f32>>,
    }
    let Answer { current, daily, hourly } = serde_json::from_str(body).map_err(|e| e.to_string())?;
    let days = daily
        .time
        .iter()
        .zip(daily.weather_code)
        .zip(daily.temperature_2m_max.iter().zip(daily.temperature_2m_min))
        .filter_map(|((time, code), (high, low))| {
            Some(Day { date: Date::parse(time)?, sky: sky(code, true).0, high: *high, low })
        })
        .collect();
    let hours = (0..hourly.time.len())
        .filter_map(|i| {
            let code = (*hourly.weather_code.get(i)?)?;
            let day = hourly.is_day.get(i).copied().flatten() != Some(0);
            Some(Hour {
                time: hourly.time[i].split_once('T')?.1.to_owned(),
                sky: sky(code, day).0,
                degrees: (*hourly.temperature_2m.get(i)?)?,
                rain: hourly.precipitation_probability.get(i).copied().flatten().unwrap_or(0.0).round() as i32,
            })
        })
        .collect();
    let sun = daily.sunrise.iter().zip(&daily.sunset).filter_map(|(up, down)| Some((minutes(up)?, minutes(down)?))).collect();
    let (sky, text) = sky(current.weather_code, current.is_day == 1);
    Ok(Forecast {
        temperature: current.temperature_2m,
        feels_like: current.apparent_temperature,
        sky,
        text,
        days,
        hours,
        humidity: current.relative_humidity_2m.round() as i32,
        wind: current.wind_speed_10m,
        wind_from: compass(current.wind_direction_10m),
        uv: daily.uv_index_max.first().copied().flatten().unwrap_or(0.0),
        sun,
        air: None,
    })
}

/// WMO hava durumu kodları.
fn sky(code: u32, day: bool) -> (Sky, &'static str) {
    match code {
        0 if day => (Sky::Clear, tr("Güneşli")),
        0 => (Sky::Night, tr("Açık hava")),
        1 | 2 if day => (Sky::Partly, tr("Parçalı bulutlu")),
        1 | 2 => (Sky::Night, tr("Az bulutlu")),
        3 => (Sky::Cloudy, tr("Bulutlu")),
        45 | 48 => (Sky::Fog, tr("Sisli")),
        51..=57 => (Sky::Rain, tr("Çisenti")),
        61..=67 => (Sky::Rain, tr("Yağmurlu")),
        71..=77 | 85 | 86 => (Sky::Snow, tr("Karlı")),
        80..=82 => (Sky::Rain, tr("Sağanak yağışlı")),
        95..=99 => (Sky::Storm, tr("Fırtınalı")),
        _ => (Sky::Cloudy, tr("Bulutlu")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units_are_only_changed_while_showing() {
        assert_eq!((degrees_in(22.0, false), degrees_in(22.0, true)), ("22°".into(), "72°".into()));
        assert_eq!((degrees_in(-0.4, false), degrees_in(-40.0, true)), ("0°".into(), "-40°".into()));
        assert_eq!((speed(12.6, false), speed(100.0, true)), (13, 62));
    }

    #[test]
    fn forecast_is_read() {
        let body = r#"{"current":{"time":"2026-12-24T01:15","temperature_2m":2.4,"apparent_temperature":-0.6,"weather_code":3,"is_day":0},
            "daily":{"time":["2026-12-24","2026-12-25"],"weather_code":[3,80],"temperature_2m_max":[11.1,14.6],"temperature_2m_min":[2.1,-4.8]}}"#;
        let forecast = parse_forecast(body).unwrap();
        assert_eq!((forecast.temperature, forecast.feels_like, forecast.text), (2.4, -0.6, "Bulutlu"));
        assert_eq!(forecast.days[1], Day { date: Date::new(2026, 12, 25), sky: Sky::Rain, high: 14.6, low: -4.8 });
    }

    #[test]
    fn hours_sun_and_air_are_read() {
        let body = r#"{"current":{"temperature_2m":2.4,"apparent_temperature":-0.6,"weather_code":3,"is_day":0,
            "relative_humidity_2m":81,"wind_speed_10m":12.6,"wind_direction_10m":350},
            "hourly":{"time":["2026-12-24T14:00","2026-12-24T15:00"],"temperature_2m":[7.6,null],
            "precipitation_probability":[35,null],"weather_code":[61,3],"is_day":[1,1]},
            "daily":{"time":["2026-12-24"],"weather_code":[3],"temperature_2m_max":[11.1],"temperature_2m_min":[2.1],
            "sunrise":["2026-12-24T07:09"],"sunset":["2026-12-24T16:31"],"uv_index_max":[1.6]}}"#;
        let f = parse_forecast(body).unwrap();
        assert_eq!(f.hours, [Hour { time: "14:00".into(), sky: Sky::Rain, degrees: 7.6, rain: 35 }]);
        assert_eq!((f.humidity, f.wind, f.wind_from, f.uv), (81, 12.6, "K", 1.6));
        assert_eq!(f.sun, [(429, 991)]);
        let air = parse_air(r#"{"current":{"european_aqi":42,"pm2_5":18.3,"pm10":null}}"#).unwrap();
        assert_eq!((air.index, air.text(), air.coarse), (42, "Orta", 0.0));
    }

    #[test]
    fn places_are_told_apart_by_region() {
        let body = r#"{"results":[{"name":"Ankara","latitude":39.9,"longitude":32.8,"admin1":"Ankara","country":"Türkiye"},
            {"name":"Ankaran","latitude":45.5,"longitude":13.7,"country":"Slovenya"}]}"#;
        let places = parse_places(body).unwrap();
        assert_eq!(places[0].region, "Türkiye");
        assert_eq!(places[1].region, "Slovenya");
        assert!(parse_places(r#"{"generationtime_ms":0.1}"#).unwrap().is_empty());
    }

    #[test]
    fn turkish_names_are_encoded() {
        assert_eq!(http::encode("İzmir a"), "%C4%B0zmir%20a");
    }
}
