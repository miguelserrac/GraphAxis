//! Normalización de nombres para comparar entidades y lugares.

/// Minúsculas sin tildes ni otros diacríticos latinos.
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        let plain = match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' | 'ā' | 'ă' | 'ą' | 'ạ' | 'ả' => 'a',
            'é' | 'è' | 'ë' | 'ê' | 'ē' | 'ė' | 'ę' | 'ě' | 'ế' | 'ệ' | 'ə' => 'e',
            'í' | 'ì' | 'ï' | 'î' | 'ī' | 'į' | 'ı' | 'ĩ' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' | 'ø' | 'ō' | 'ő' | 'ơ' | 'ồ' | 'ộ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' | 'ū' | 'ů' | 'ű' | 'ų' | 'ũ' | 'ư' => 'u',
            'ý' | 'ÿ' => 'y',
            'ñ' | 'ń' | 'ň' | 'ņ' => 'n',
            'ç' | 'ć' | 'č' | 'ĉ' | 'ċ' => 'c',
            'š' | 'ś' | 'ş' | 'ș' | 'ŝ' => 's',
            'ž' | 'ź' | 'ż' => 'z',
            'ł' | 'ľ' | 'ĺ' | 'ļ' => 'l',
            'ř' | 'ŕ' => 'r',
            'ť' | 'ţ' | 'ț' => 't',
            'ď' | 'đ' | 'ð' => 'd',
            'ğ' | 'ģ' | 'ġ' | 'ĝ' => 'g',
            'ķ' => 'k',
            'ħ' | 'ĥ' => 'h',
            'ß' => {
                out.push('s');
                's'
            }
            'æ' => {
                out.push('a');
                'e'
            }
            'œ' => {
                out.push('o');
                'e'
            }
            'þ' => {
                out.push('t');
                'h'
            }
            // Diacríticos sueltos de un texto descompuesto.
            '\u{300}'..='\u{36f}' => continue,
            c => c,
        };
        out.push(plain);
    }
    out
}

/// Palabras de un nombre: sin tildes ni puntuación y con las siglas unidas, de
/// modo que «S.L.», «S. L.» y «SL» son la misma.
pub fn words(s: &str) -> Vec<String> {
    let plain: String = fold(s)
        .chars()
        .filter(|c| !matches!(c, '.' | '\'' | '’' | '´' | '`'))
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    let mut out: Vec<String> = Vec::new();
    let mut joined = false;
    for w in plain.split_whitespace() {
        let letter = w.chars().count() == 1 && w.chars().all(char::is_alphabetic);
        match out.last_mut() {
            // Letras sueltas seguidas: una sigla escrita con espacios.
            Some(last) if letter && joined => last.push_str(w),
            _ => out.push(w.to_owned()),
        }
        joined = letter;
    }
    out
}

/// Formas societarias que no distinguen a una empresa de otra.
const LEGAL: [&str; 62] = [
    "sl",
    "slu",
    "sll",
    "slp",
    "slne",
    "sa",
    "sau",
    "sal",
    "sad",
    "sc",
    "scp",
    "scl",
    "scoop",
    "coop",
    "cb",
    "aie",
    "ute",
    "ltd",
    "ltda",
    "limited",
    "limitada",
    "llc",
    "lc",
    "llp",
    "lp",
    "plc",
    "inc",
    "incorporated",
    "corp",
    "corporation",
    "co",
    "company",
    "cia",
    "gmbh",
    "mbh",
    "ag",
    "kg",
    "kgaa",
    "ug",
    "ohg",
    "se",
    "sarl",
    "sas",
    "sasu",
    "eurl",
    "snc",
    "srl",
    "spa",
    "bv",
    "nv",
    "ab",
    "oy",
    "oyj",
    "aps",
    "asa",
    "kft",
    "zrt",
    "sro",
    "doo",
    "pty",
    "pte",
    "cv",
];

/// Formas de varias palabras, de la más larga a la más corta.
const LONG_LEGAL: [&[&str]; 6] = [
    &["sociedad", "de", "responsabilidad", "limitada"],
    &["sociedad", "limitada", "unipersonal"],
    &["sociedad", "anonima", "unipersonal"],
    &["sociedad", "limitada"],
    &["sociedad", "anonima"],
    &["sociedad", "cooperativa"],
];

/// Palabras que identifican a una entidad, sin la forma societaria final.
pub fn entity_words(s: &str) -> Vec<String> {
    let mut w = words(s);
    loop {
        let long = LONG_LEGAL
            .iter()
            .find(|l| w.len() > l.len() && w[w.len() - l.len()..].iter().eq(l.iter()));
        if let Some(l) = long {
            w.truncate(w.len() - l.len());
            continue;
        }
        let Some(last) = w.last().filter(|_| w.len() > 1) else {
            return w;
        };
        // «S.A. de C.V.» deja un «de» suelto al quitar las siglas.
        let link = matches!(last.as_str(), "de" | "y" | "and");
        if !link && !LEGAL.contains(&last.as_str()) {
            return w;
        }
        w.pop();
    }
}

/// Parecido entre dos textos en `[0, 1]`: ediciones necesarias, contando como
/// una sola el intercambio de dos letras seguidas, respecto a la longitud.
pub fn similarity(a: &str, b: &str) -> f64 {
    if a == b {
        return 1.0;
    }
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let longest = a.len().max(b.len());
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let mut before: Vec<usize> = Vec::new();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut row = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let swap = usize::from(a[i - 1] != b[j - 1]);
            let mut d = (prev[j] + 1).min(row[j - 1] + 1).min(prev[j - 1] + swap);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d = d.min(before[j - 2] + 1);
            }
            row[j] = d;
        }
        before = std::mem::replace(&mut prev, row);
    }
    1.0 - prev[b.len()] as f64 / longest as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legal_forms_punctuation_and_accents_are_ignored() {
        let same = [
            ("Duero Consulting SL", "Duero Consulting, S.L."),
            ("DUERO  CONSULTING", "Duero Consulting S. L. U."),
            (
                "Logística Ibérica Sociedad Anónima",
                "Logistica Iberica, S.A.",
            ),
            ("Grupo Sol S.A. de C.V.", "GRUPO SOL"),
            ("Müller GmbH & Co. KG", "Muller"),
            ("O'Brien Ltd.", "OBrien Limited"),
        ];
        for (a, b) in same {
            assert_eq!(entity_words(a), entity_words(b), "{a} · {b}");
        }
        // Un nombre que solo es una sigla se conserva.
        assert_eq!(entity_words("S.A."), ["sa"]);
        assert_eq!(entity_words("SL SA"), ["sl"]);
        assert_ne!(entity_words("Planta A"), entity_words("Planta B"));
    }

    #[test]
    fn similarity_counts_edits() {
        assert_eq!(similarity("casa", "casa"), 1.0);
        assert_eq!(similarity("casa", "caso"), 0.75);
        assert_eq!(similarity("duero", "udero"), 0.8);
        assert_eq!(similarity("", "a"), 0.0);
        assert_eq!(similarity("abc", "xyz"), 0.0);
    }
}
