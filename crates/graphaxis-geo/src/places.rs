//! Tabla local de países y ciudades.

use crate::{distance::haversine_km, reader::Reader, LatLon};
use graphaxis_core::{
    names::{fold, words},
    view::Lang,
};
use std::{collections::HashMap, sync::OnceLock};

pub struct Country {
    pub iso2: &'static str,
    pub iso3: &'static str,
    pub es: &'static str,
    pub en: &'static str,
    /// Punto donde Natural Earth rotula el país.
    pub at: LatLon,
}

impl Country {
    pub fn name(&self, l: Lang) -> &'static str {
        l.t(self.es, self.en)
    }
}

pub struct City {
    pub name: &'static str,
    /// Índice en [`Places::countries`].
    pub country: u16,
    /// Provincia, estado o región.
    pub region: &'static str,
    pub population: u32,
    pub capital: bool,
    pub at: LatLon,
}

/// Índice de lugares. Ocupa memoria solo desde la primera consulta.
pub struct Places {
    pub countries: Vec<Country>,
    /// De mayor a menor población.
    pub cities: Vec<City>,
    codes: HashMap<String, u16>,
    country_names: HashMap<String, Vec<u16>>,
    city_names: HashMap<String, Vec<u16>>,
}

/// Dos entradas a menos de esta distancia y en el mismo país son la misma ciudad.
const SAME_CITY_KM: f64 = 30.0;

static PLACES: OnceLock<Places> = OnceLock::new();
static DATA: &[u8] = include_bytes!("../data/places.bin");

/// Nombre comparable: sin mayúsculas, tildes ni puntuación.
pub fn key(s: &str) -> String {
    words(s).join(" ")
}

impl Places {
    pub fn get() -> &'static Self {
        PLACES.get_or_init(Self::read)
    }

    /// Si la tabla ya se ha cargado.
    pub fn loaded() -> bool {
        PLACES.get().is_some()
    }

    fn read() -> Self {
        let mut r = Reader::new(DATA, b"GXP1");
        let mut p = Self {
            countries: Vec::new(),
            cities: Vec::new(),
            codes: HashMap::new(),
            country_names: HashMap::new(),
            city_names: HashMap::new(),
        };
        let add = |m: &mut HashMap<String, Vec<u16>>, name: &str, i: u16| {
            let v = m.entry(key(name)).or_default();
            if !v.contains(&i) {
                v.push(i);
            }
        };
        let at = |r: &mut Reader<'_>| {
            let (lat, lon) = (r.degrees(), r.degrees());
            LatLon { lat, lon }
        };
        for i in 0..r.uint() as u16 {
            let [iso2, iso3, es, en] = [r.text(), r.text(), r.text(), r.text()];
            for n in r.texts().into_iter().chain([es, en]) {
                add(&mut p.country_names, n, i);
            }
            for c in [iso2, iso3] {
                p.codes.entry(fold(c)).or_insert(i);
            }
            let at = at(&mut r);
            p.countries.push(Country {
                iso2,
                iso3,
                es,
                en,
                at,
            });
        }
        for i in 0..r.uint() as u16 {
            let name = r.text();
            for n in r.texts().into_iter().chain([name]) {
                add(&mut p.city_names, n, i);
            }
            let country = r.uint() as u16;
            let region = r.text();
            let k = r.uint();
            p.cities.push(City {
                name,
                country,
                region,
                population: (k / 2) as u32,
                capital: k % 2 == 1,
                at: at(&mut r),
            });
        }
        p
    }

    /// Países que se llaman así o tienen ese código. Más de uno es ambiguo.
    pub fn country(&self, text: &str) -> &[u16] {
        let k = key(text);
        match self.codes.get(&k) {
            Some(i) => std::slice::from_ref(i),
            None => self.country_names.get(&k).map_or(&[], Vec::as_slice),
        }
    }

    /// Código ISO de dos letras de un texto que nombra un solo país.
    pub fn iso2(&self, text: &str) -> Option<&'static str> {
        match self.country(text) {
            [i] => Some(self.countries[*i as usize].iso2),
            _ => None,
        }
    }

    /// Ciudades con ese nombre, en el país indicado si se conoce, de mayor a
    /// menor. Admite «Valencia, España» y «Valencia (Carabobo)».
    pub fn city(&self, text: &str, country: Option<u16>) -> Vec<u16> {
        let all = self
            .city_names
            .get(&key(text))
            .map_or(&[][..], Vec::as_slice);
        let mut found = self.within(all, country, None);
        if found.is_empty() {
            let cut = text.find([',', '(', '/']).map(|i| text.split_at(i));
            if let Some((name, rest)) = cut {
                let rest = key(rest);
                let all = self
                    .city_names
                    .get(&key(name))
                    .map_or(&[][..], Vec::as_slice);
                let hint = match self.country(&rest) {
                    [i] => Some(*i),
                    _ => None,
                };
                found = match (country, hint) {
                    // Lo que dice el propio texto no puede contradecir al país.
                    (Some(a), Some(b)) if a != b => Vec::new(),
                    (_, Some(b)) => self.within(all, Some(b), None),
                    _ => self.within(all, country, Some(&rest)),
                };
            }
        }
        found
    }

    fn within(&self, all: &[u16], country: Option<u16>, region: Option<&str>) -> Vec<u16> {
        let mut out: Vec<u16> = Vec::new();
        for &i in all {
            let c = &self.cities[i as usize];
            let fits =
                country.is_none_or(|k| k == c.country) && region.is_none_or(|r| key(c.region) == r);
            let twin = |&j: &u16| {
                let o = &self.cities[j as usize];
                o.country == c.country && haversine_km(o.at, c.at) < SAME_CITY_KM
            };
            if fits && !out.iter().any(twin) {
                out.push(i);
            }
        }
        out.sort_unstable();
        out
    }

    /// «Valencia · Carabobo, Venezuela».
    pub fn city_name(&self, i: u16, l: Lang) -> String {
        let c = &self.cities[i as usize];
        let country = self.countries[c.country as usize].name(l);
        if c.region.is_empty() {
            format!("{} · {country}", c.name)
        } else {
            format!("{} · {}, {country}", c.name, c.region)
        }
    }
}
