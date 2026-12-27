//! Dictionaries for spelling that someone can download, on the page “Keyboard”. The text daemon looks into the folder that
//! `dictionary.sh` puts them into. The checksums are of the files at the commit that is in there.

use std::sync::Arc;

use byo_kit::component::{Component, Download, Heard, Installer, News};
use byo_kit::out::SharedOut;
use byo_kit::page::Page;

use crate::parts::{button, card, row};

pub struct Dictionary {
    /// The name of its files
    pub code: &'static str,
    component: Component,
}

impl Dictionary {
    fn language(&self) -> &'static str {
        let name = self.component.name;
        name.strip_suffix(" dictionary").unwrap_or(name)
    }
}

/// `arguments` are those of `dictionary.sh`.
const fn dictionary(
    name: &'static str,
    license: &'static str,
    size: &'static str,
    arguments: &'static [&'static str],
) -> Dictionary {
    Dictionary {
        code: arguments[0],
        component: Component {
            name,
            why: "Required to check spelling in this language.",
            from: "github.com/LibreOffice/dictionaries",
            license,
            size,
            download: Some(Download {
                script: include_str!("dictionary.sh"),
                arguments,
                systems: &[],
            }),
            packages: &[],
        },
    }
}

/// What was said about a download, and about which
pub struct Said(u64, News);

type Tell = Arc<dyn Fn(Said) + Send + Sync>;

#[derive(Default)]
pub struct Dictionaries {
    tell: Option<Tell>,
    /// Which of [`ALL`] is on its way, or was the last one
    getting: Option<(usize, Installer)>,
    /// How many there were, as one that was stopped may still say something
    number: u64,
    shows_all: bool,
}

/// `de` for `de_DE`
pub fn language_of(code: &str) -> &str {
    code.split(['_', '-']).next().unwrap_or(code)
}

/// Whether one is there. Those of some systems are called `de_DE_frami`.
fn is_there(code: &str, installed: &[String]) -> bool {
    let is_close = |n: &String| {
        let rest = n.strip_prefix(code).filter(|_| code.contains('_'));
        n == code || rest.is_some_and(|r| r.starts_with('_'))
    };
    installed.iter().any(is_close)
}

/// Those for the languages of the system that aren't there: for that country, or else all of the language
fn suggested(languages: &[String], installed: &[String]) -> Vec<usize> {
    let mut all: Vec<usize> = Vec::new();
    for wanted in languages {
        let own: Vec<usize> = match ALL.iter().position(|d| d.code == wanted) {
            Some(_) if is_there(wanted, installed) => continue,
            Some(i) => vec![i],
            None => {
                let language = language_of(wanted);
                if installed.iter().any(|n| language_of(n) == language) {
                    continue;
                }
                let is_same = |i: &usize| language_of(ALL[*i].code) == language;
                (0..ALL.len()).filter(is_same).collect()
            }
        };
        let new: Vec<usize> = own.into_iter().filter(|i| !all.contains(i)).collect();
        all.extend(new);
    }
    all
}

impl Dictionaries {
    /// Who gets the news, to give them to `hear`
    pub fn tell(&mut self, tell: impl Fn(Said) + Send + Sync + 'static) {
        self.tell = Some(Arc::new(tell));
    }

    pub fn is_busy(&self) -> bool {
        let getting = self.getting.as_ref();
        getting.is_some_and(|(_, installer)| installer.is_running())
    }

    pub fn stop(&mut self, out: &SharedOut) {
        if let Some((_, installer)) = &mut self.getting {
            installer.act("stop-component", out);
        }
    }

    fn start(&mut self, i: usize, out: &SharedOut) {
        if self.is_busy() || i >= ALL.len() {
            return;
        }
        if self.getting.as_ref().is_none_or(|(last, _)| *last != i) {
            let mut installer = Installer::new(&ALL[i].component, crate::APP);
            self.number += 1;
            if let Some(tell) = self.tell.clone() {
                let number = self.number;
                installer.tell(move |news| tell(Said(number, news)));
            }
            self.getting = Some((i, installer));
        }
        if let Some((_, installer)) = &mut self.getting {
            installer.act("get-component", out);
        }
    }

    /// Returns whether it was about this.
    pub fn event(&mut self, kind: &str, id: &str, out: &SharedOut) -> bool {
        if let Some((_, installer)) = &mut self.getting
            && installer.event(kind, id, out)
        {
            return true;
        }
        if kind != "press" {
            return false;
        }
        if id == "dictionaries-show" {
            self.shows_all = !self.shows_all;
        } else if let Some(i) = id.strip_prefix("do-get-component-") {
            if let Ok(i) = i.parse() {
                self.start(i, out);
            }
        } else if id.starts_with("do-stop-component-") {
            self.stop(out);
        } else {
            return false;
        }
        true
    }

    /// Returns the name of one that has arrived.
    pub fn hear(&mut self, Said(number, news): Said, out: &SharedOut) -> Option<&'static str> {
        let (i, installer) = self.getting.as_mut()?;
        if number != self.number || installer.hear(news, out) != Heard::Installed {
            return None;
        }
        let code = ALL[*i].code;
        self.getting = None;
        Some(code)
    }

    pub fn draw(&self, languages: &[String], installed: &[String], page: &mut Page) {
        let mut shown = suggested(languages, installed);
        // It stays where people have seen it, or can at least be stopped.
        let last = self.getting.as_ref().map(|(i, _)| *i);
        if let Some(last) = last.filter(|i| !shown.contains(i)) {
            shown.push(last);
        }
        if self.shows_all {
            let others = (0..ALL.len()).filter(|i| !is_there(ALL[*i].code, installed));
            let others: Vec<usize> = others.filter(|i| !shown.contains(i)).collect();
            shown.extend(others);
        }
        card("dictionaries", "Dictionaries", page, |page| {
            let (note, label) = match self.shows_all {
                true => ("From the LibreOffice project", "Show Fewer"),
                false => ("From the LibreOffice project", "Show All"),
            };
            for i in shown {
                self.draw_row(i, page);
            }
            row(
                "dictionaries-more-r",
                "More languages",
                note,
                page,
                |page| {
                    button("dictionaries-show", label, "ghost", page);
                },
            );
        });
    }

    fn draw_row(&self, i: usize, page: &mut Page) {
        let Dictionary { component, .. } = &ALL[i];
        let end = format!("-{i}");
        let own = self.getting.as_ref().filter(|(at, _)| *at == i);
        let new;
        let installer = match own {
            Some((_, installer)) => installer,
            None => {
                new = Installer::new(component, crate::APP);
                &new
            }
        };
        let shown = installer.shown();
        let id = format!("dictionary{end}");
        row(&id, ALL[i].language(), &shown.status(), page, |page| {
            // One after the other
            if own.is_some() || !self.is_busy() {
                shown.draw_button(&end, page);
            }
        });
    }
}

pub static ALL: [Dictionary; 57] = [
    dictionary(
        "Afrikaans dictionary",
        "LGPL 2.1",
        "1.3 MB",
        &[
            "af_ZA",
            "1251347",
            "fdfcdd04d700fc4ac94be63930167fa942ee5ffb471b52a6f4e0c68362dd63d2",
            "af_ZA/af_ZA.aff",
            "8d806f90146059ea18b49c2352d188bd27dcc571a06815794facaa176aa5a5de",
            "af_ZA/af_ZA.dic",
            "e00c86cb0a1c0499380770750f545b5d0308d6cb35d25014cef6891c2fe5f255",
            "af_ZA/README_af_ZA.txt",
        ],
    ),
    dictionary(
        "Arabic dictionary",
        "GPL 2, LGPL 2.1 or MPL 1.1",
        "7.3 MB",
        &[
            "ar",
            "7305062",
            "cec30b8621001e49618feb05aec1984c5fcfbf7d2ec309901d5cbf66585217a3",
            "ar/ar.aff",
            "2a3e5367f61c1583734db9d66734f5603e6be5c2d227cf5c5cd7e4ca586e34fe",
            "ar/ar.dic",
            "73480d918cd78d655508e80aa88c022cbd53634524a0f714b5f2519f2cf19124",
            "ar/COPYING.txt",
            "5ead684ae5211ccf615686959e24bd21ef6eebbb6195997529fda08b993f615e",
            "ar/README_ar.txt",
        ],
    ),
    dictionary(
        "Belarusian dictionary",
        "CC BY-SA 4.0 or LGPL 3",
        "11 MB",
        &[
            "be_BY",
            "10791810",
            "0a7f8246a352e7eea61f88d44a200a277a8a5dd5b06f1d7725f16138d1b751c1",
            "be_BY/be-official.aff",
            "86237db80ddf5dc68d4319abed4de709a2096835042b332cf323207c13e869cd",
            "be_BY/be-official.dic",
            "8e11338bf07f3fc3eea1add0a091c3da4e1e0504a63f909790dabeef27de1ec3",
            "be_BY/README_be_BY.txt",
        ],
    ),
    dictionary(
        "Bengali dictionary",
        "GPL 2",
        "2.4 MB",
        &[
            "bn_BD",
            "2381115",
            "6beeacefab0f691cb415c9ab8de227091a3be65510c3d8c0479513b261e61b97",
            "bn_BD/bn_BD.aff",
            "cfc78b361861a726d22f0654d7c4e0b47f843c4a9e8b605c4c99e91ea683e116",
            "bn_BD/bn_BD.dic",
            "204d8eff92f95aac4df6c8122bc1505f468f3a901e5a4cc08940e0ede1938994",
            "bn_BD/COPYING",
        ],
    ),
    dictionary(
        "Breton dictionary",
        "LGPL",
        "4.0 MB",
        &[
            "br_FR",
            "3982031",
            "108c2d8ed86695497e60a0111013a69af4d18326722f61ec45ba041239919abe",
            "br_FR/br_FR.aff",
            "2722fae5934b07e8994a108826b5ca9b9040cdfffc5a07c776b90f4d8b7560a4",
            "br_FR/br_FR.dic",
            "c18caeafd08d41f44ded3c79e911c77d0940a97cebd7594486fee3e5d0c07744",
            "br_FR/LICENSES-en.txt",
        ],
    ),
    dictionary(
        "Bulgarian dictionary",
        "GPL 2",
        "1.6 MB",
        &[
            "bg_BG",
            "1642499",
            "cb6bfc56d6b1e70c812061086d7ec5ad6aaf6d35acd927a035f1cee0188ea477",
            "bg_BG/bg_BG.aff",
            "416f956a6e8f607565113eafc8bd35a4a5720df28c100b20e023845868b963cb",
            "bg_BG/bg_BG.dic",
            "100035c1d3964e5528165e539619e2c5c01a421771daa43329809e06d779d692",
            "bg_BG/COPYING",
        ],
    ),
    dictionary(
        "Catalan dictionary",
        "LGPL 2.1 or GPL 2",
        "3.1 MB",
        &[
            "ca",
            "3139235",
            "abcca353b16af2d91be51d68899f47e5076a47489d08f696717fbac44074ddb8",
            "ca/dictionaries/ca.aff",
            "4838bb46776f5d82a3823aa7abb17cd00b9dc0c301d1b6d002e1ab6558fa07ca",
            "ca/dictionaries/ca.dic",
            "e1931218994ce97e1d92fe57173838cd8a2c4de78fc4687f7e58bd2b3218272d",
            "ca/LICENSES-en.txt",
            "ebdec61a0083bf2435879e236d6de44bab2959ad03bcce2a0d8ad4190097810c",
            "ca/README_ca.txt",
        ],
    ),
    dictionary(
        "Croatian dictionary",
        "GPL 2, LGPL 2.1 or MPL 1.1",
        "0.8 MB",
        &[
            "hr_HR",
            "828085",
            "b33461b41ec30851f901af70dc44a2be6d3ad90196ff2d5b01e60695d8182465",
            "hr_HR/hr_HR.aff",
            "9c517653968a69389ee240b658b12c9db3ea00ce5415086ab76ade5a725e469d",
            "hr_HR/hr_HR.dic",
            "b850923a46efe6acb7d7fa5c314e9d413bcf0b039c67168266351936aa2d976f",
            "hr_HR/README_hr_HR.txt",
        ],
    ),
    dictionary(
        "Czech dictionary",
        "GPL",
        "3.8 MB",
        &[
            "cs_CZ",
            "3840452",
            "7ecb20620ecd46ebd9c36f3f33e69dd4eda385cba5b2bb4e6bc396d910e297f7",
            "cs_CZ/cs_CZ.aff",
            "d8e8c88c006fdae72dac8c85df11b0c99a773e05a4ab0fcbe92244876668ca74",
            "cs_CZ/cs_CZ.dic",
            "0fe6d017aa91ffb58146d19160f8207900cc0c49d5fffef0b1a7d3a364cb29bd",
            "cs_CZ/README_en.txt",
            "24d1d07409b62e8e6f0ee114991d4749d3e97b05ea19feca835916af67312720",
            "cs_CZ/README_cs.txt",
        ],
    ),
    dictionary(
        "Danish dictionary",
        "GPL 2, LGPL 2.1 or MPL 1.1",
        "4.0 MB",
        &[
            "da_DK",
            "3977895",
            "ee4fe193d19b72aa64bc0d2b9bcdf44ee44f11d9b4e7dcf6da36fd0e91528561",
            "da_DK/da_DK.aff",
            "298aabeca362ee2c71836c5c7748d22080a460bd7193e6fbd2471f27a70d0fd3",
            "da_DK/da_DK.dic",
            "9508f4ec9e14a3d2a3360dd694881440d0d73fe1fe076e547639e5fe33c7b42d",
            "da_DK/README_da_DK.txt",
        ],
    ),
    dictionary(
        "Dutch dictionary",
        "BSD or CC BY 3.0",
        "2.6 MB",
        &[
            "nl_NL",
            "2560623",
            "f0233d4f721f4661cf5f4d05ed2739549322bf3b6b66764b55a38257e1e16e6f",
            "nl_NL/nl_NL.aff",
            "bc28af45307700a9927ad5719184da44dfd7eed4f707b8c1477f6d8a21b586a6",
            "nl_NL/nl_NL.dic",
            "2189c248cbc054445aeac6cd65b87eebd0a115efeb55ed498b0f2a73441805dd",
            "nl_NL/LICENSE.txt",
        ],
    ),
    dictionary(
        "English (Australia) dictionary",
        "SCOWL, like MIT",
        "0.6 MB",
        &[
            "en_AU",
            "573273",
            "e746c882dd6f303c2c46e7452804b9201115a6942cfeb15f18f8edf774d2e24e",
            "en/en_AU.aff",
            "aa07c46571f306b79fc1bc534357ed357af15687381b26f891ba66e8a2caed89",
            "en/en_AU.dic",
            "f0897dcfdf058bcfc93fbc8e7e1b5da4c27ae9e175ee3a9242e887f02eb84a8b",
            "en/README_en_AU.txt",
        ],
    ),
    dictionary(
        "English (Canada) dictionary",
        "SCOWL, like MIT",
        "0.6 MB",
        &[
            "en_CA",
            "570520",
            "e746c882dd6f303c2c46e7452804b9201115a6942cfeb15f18f8edf774d2e24e",
            "en/en_CA.aff",
            "53096689870246a78fa408b1e7a8c49bc140bd466a84a384cfb509445fff7173",
            "en/en_CA.dic",
            "86700e39b2307dda4c087ad3505a1e634a5b4d518ab808c398a16d21ebe957e2",
            "en/README_en_CA.txt",
        ],
    ),
    dictionary(
        "English (South Africa) dictionary",
        "LGPL 2.1",
        "1.1 MB",
        &[
            "en_ZA",
            "1077684",
            "5ddaf2bd123df16cbb887adf7dd835593200d0454703c461714886833c9ddec9",
            "en/en_ZA.aff",
            "a438af6c6bfa9b25208d72c6ebf53507e178d6e6d285895e97870c36193433b1",
            "en/en_ZA.dic",
            "116ade99dd4a92715b21ae5b358a1a8cc814c76c0d6e582fdba4870835d1a6e2",
            "en/README_en_ZA.txt",
        ],
    ),
    dictionary(
        "English (United Kingdom) dictionary",
        "LGPL",
        "1.3 MB",
        &[
            "en_GB",
            "1285373",
            "0fd6ed120ef28957847d98ba5149b117e27116cf81b5aa36208453f6755a36fd",
            "en/en_GB.aff",
            "04e90f34f5263bf26780e9c4a442e9ad16584e227af49ddd1b3b21b01df5b29c",
            "en/en_GB.dic",
            "18b5833de60a52ffcb6e5b6b5048bb5a5d910acfecd5b096985b77058223880c",
            "en/README_en_GB.txt",
        ],
    ),
    dictionary(
        "English (United States) dictionary",
        "SCOWL, like MIT",
        "0.6 MB",
        &[
            "en_US",
            "570699",
            "e746c882dd6f303c2c46e7452804b9201115a6942cfeb15f18f8edf774d2e24e",
            "en/en_US.aff",
            "f0b1a234bd178bdd01875b2a392a9647f888b8fe879f79c52aae62c2759b3647",
            "en/en_US.dic",
            "168b4c01cb841f766a72f310b065c04d09cff46376c37a81d799593ce751c371",
            "en/README_en_US.txt",
        ],
    ),
    dictionary(
        "Esperanto dictionary",
        "GPL 2 or newer",
        "0.4 MB",
        &[
            "eo",
            "432265",
            "28d48b2d17c9fd20ae9924f14dc2832c8277c9d03715f939957e2c93bcd767b1",
            "eo/eo.aff",
            "d3d8f84c7b5d6fcb348ce8c11b07c70e007c4b0075350d6bd796196419d42ac4",
            "eo/eo.dic",
            "8ceb4b9ee5adedde47b31e975c1d90c73ad27b6b165a1dcd80c7c545eb65b903",
            "eo/license-en.txt",
        ],
    ),
    dictionary(
        "Estonian dictionary",
        "LGPL and that of EKI",
        "4.7 MB",
        &[
            "et_EE",
            "4676155",
            "2fa53b7853762ec8c63ffa14b2d96d23433e3f2c2d3d218ad7c2461673099f95",
            "et_EE/et_EE.aff",
            "cd1378434aefeaa8a31f49369dbf71caf4e6340badb5c2cf7a55820933ed4f13",
            "et_EE/et_EE.dic",
            "4cff6a48ea9168d545316ab96bac24eff4745bf198cbdd9f57eb10a9d8f93f0d",
            "et_EE/README_et_EE.txt",
        ],
    ),
    dictionary(
        "French dictionary",
        "MPL 2.0",
        "1.4 MB",
        &[
            "fr",
            "1439118",
            "c176610cd5dc4846806a65ddd029f422d87978bf58f224aa44222662a16a2de5",
            "fr_FR/dictionaries/fr.aff",
            "b78a868e31dd6e373b6c3217969afb898a9acde828a5e7ef97308da42218c88c",
            "fr_FR/dictionaries/fr.dic",
            "4a25abf740ad6ba5e8d0cfc0d2ffadc3c13c303f8fe389f323b061a389350f83",
            "fr_FR/dictionaries/README_dict_fr.txt",
        ],
    ),
    dictionary(
        "Galician dictionary",
        "AGPL 3",
        "9.5 MB",
        &[
            "gl_ES",
            "9489795",
            "76c848fc7704be8ea035926fb524b6379d572212f10eb8cb8e847e98442b2f3a",
            "gl/gl_ES.aff",
            "9c0b9128a73473fde3199e807a78252c39a3885db1d0db161a2b0fcd286c7a4b",
            "gl/gl_ES.dic",
            "1cf732806d5e30c414c72034cc9ab07a56e4525fb76a31adefc7a3aa22bd05f8",
            "gl/README",
        ],
    ),
    dictionary(
        "German (Austria) dictionary",
        "GPL 2 or 3",
        "4.4 MB",
        &[
            "de_AT",
            "4432268",
            "8b428f6215e36e145626e3d150cd0ffe273e1ad9a9ec0a1bbd31ee468ee39edc",
            "de/de_AT_frami.aff",
            "d821e0a5a029b66df696c982a4cd55eb792139c33716ccbde364941db2448cbb",
            "de/de_AT_frami.dic",
            "c141f4f79c428b7348b5012836f4ad3db4d124f288f15effc22696dc876512ae",
            "de/README_de_DE_frami.txt",
            "e7431ac20e815b6797369e802f9e4bb1b0082485060d8b096235f035d741bd89",
            "de/COPYING_GPLv2",
            "8ceb4b9ee5adedde47b31e975c1d90c73ad27b6b165a1dcd80c7c545eb65b903",
            "de/COPYING_GPLv3",
        ],
    ),
    dictionary(
        "German (Germany) dictionary",
        "GPL 2 or 3",
        "4.4 MB",
        &[
            "de_DE",
            "4429861",
            "646bf3333ac69c23e9d794533ee5241d6f755c359e8fe10a648f87613743d594",
            "de/de_DE_frami.aff",
            "4ca3c958b0e5545910999bc246f668840bf8ede3df8e5e6790d05edd5a586c38",
            "de/de_DE_frami.dic",
            "c141f4f79c428b7348b5012836f4ad3db4d124f288f15effc22696dc876512ae",
            "de/README_de_DE_frami.txt",
            "e7431ac20e815b6797369e802f9e4bb1b0082485060d8b096235f035d741bd89",
            "de/COPYING_GPLv2",
            "8ceb4b9ee5adedde47b31e975c1d90c73ad27b6b165a1dcd80c7c545eb65b903",
            "de/COPYING_GPLv3",
        ],
    ),
    dictionary(
        "German (Switzerland) dictionary",
        "GPL 2 or 3",
        "4.4 MB",
        &[
            "de_CH",
            "4431267",
            "d86884be4c3f07e5e08057884856feabf2872b4e2f90a587a11376082bc4126b",
            "de/de_CH_frami.aff",
            "80a4df38cdc3e16d2f042f8eba4a99668ab9c075662e4262c62f8bba46c7bd16",
            "de/de_CH_frami.dic",
            "c141f4f79c428b7348b5012836f4ad3db4d124f288f15effc22696dc876512ae",
            "de/README_de_DE_frami.txt",
            "e7431ac20e815b6797369e802f9e4bb1b0082485060d8b096235f035d741bd89",
            "de/COPYING_GPLv2",
            "8ceb4b9ee5adedde47b31e975c1d90c73ad27b6b165a1dcd80c7c545eb65b903",
            "de/COPYING_GPLv3",
        ],
    ),
    dictionary(
        "Greek dictionary",
        "MPL 1.1, GPL 2 or LGPL 2.1",
        "10 MB",
        &[
            "el_GR",
            "10143282",
            "868dfe13ad7d34251915a745e44d38542831463d56e60732ba3a5bc1dcca582a",
            "el_GR/el_GR.aff",
            "e5b9b9c2cf05bbc59e03fe302b462dae85968f822f4fc219a8ed2879d6943720",
            "el_GR/el_GR.dic",
            "8b942846bba64ac1b28c38aee294f1667d0063e2162d59030d0da09332e8c342",
            "el_GR/README_el_GR.txt",
        ],
    ),
    dictionary(
        "Hebrew dictionary",
        "AGPL 3",
        "7.9 MB",
        &[
            "he_IL",
            "7876079",
            "6caf86b3a545be5614f135d33a48baa244a59aca43f051dda6173d5d9cbc7700",
            "he_IL/he_IL.aff",
            "5f5331f90ed775bd527f6fb7ad1ead9a1b7d8ce46ad640c2387d9d1dc91d3058",
            "he_IL/he_IL.dic",
            "3212469adc6113e77939c20de2c29b9cec6c917d0cae80f2554cac092198e682",
            "he_IL/README_he_IL.txt",
        ],
    ),
    dictionary(
        "Hindi dictionary",
        "GPL 2",
        "5.0 MB",
        &[
            "hi_IN",
            "5038269",
            "3ab96772dc3d1cdbec4141798efb8b7a091b92c9acbeb5dfd3c4998a5c508302",
            "hi_IN/hi_IN.aff",
            "1e01f962a02638ef73e3f8de3c44bfd854f7059d31c9fa96cff0b73a2840f9d9",
            "hi_IN/hi_IN.dic",
            "204d8eff92f95aac4df6c8122bc1505f468f3a901e5a4cc08940e0ede1938994",
            "hi_IN/COPYING",
            "2b373a1e07efe18e89c04c7f69bd540681a5926edcb478a4331d0df387861487",
            "hi_IN/README_hi_IN.txt",
        ],
    ),
    dictionary(
        "Hungarian dictionary",
        "MPL 2.0 or LGPL 3",
        "4.1 MB",
        &[
            "hu_HU",
            "4103601",
            "f3a2748dd535cfde2142ab17d0f7f8e4787b03fb25a60829c69ac8d493db4802",
            "hu_HU/hu_HU.aff",
            "97293d670ad4a3b8e7eebef7e25c6e8e939b914c64b6b4672b2bf416b768f990",
            "hu_HU/hu_HU.dic",
            "52b17fc3d53b6935eab747a71894507d702f7f0fde379c819c16cc803005fc84",
            "hu_HU/README_hu_HU.txt",
        ],
    ),
    dictionary(
        "Icelandic dictionary",
        "CC BY-SA 3.0",
        "2.8 MB",
        &[
            "is",
            "2798674",
            "0168050c64a369c55b5aeb61f9dfe484d2aa7512d78bb3fa36779ea24b467c50",
            "is/is.aff",
            "8447594fd7eb1d6d43725c4ca49b00d3f00c4c4f3ac2f2b6dfe3f56eb211d280",
            "is/is.dic",
            "a852be66ff244eb15563a39631e7d4663811ee8e5d66682e653a989e57cd13fe",
            "is/license.txt",
        ],
    ),
    dictionary(
        "Indonesian dictionary",
        "LGPL 3",
        "0.5 MB",
        &[
            "id_ID",
            "480691",
            "c625d5b237a489c452cf1f9c666600103e8093667dff89e7030a24217995dc79",
            "id/id_ID.aff",
            "775ff17a52801f3d2ee80120952fb44cc9bac6c3cf61740de775e439851a5803",
            "id/id_ID.dic",
            "97628afebc60f026f5c2b25d7491c46a5c4ee61f693e7cfa07fbd2c03605979b",
            "id/LICENSE-dict",
            "7c18fabf4169a4b7f0f7effac5309c26294d8cb354d9ed5cbc8ea2868abcf942",
            "id/README-dict.adoc",
        ],
    ),
    dictionary(
        "Italian dictionary",
        "GPL 3",
        "1.4 MB",
        &[
            "it_IT",
            "1404039",
            "951afaa19272f13555b8823e8bcf9ccf78f8fe1a07835bdfb912ab3e4d537c2b",
            "it_IT/it_IT.aff",
            "bae1e3501dcd2a923669592493b3fde6c02aae7c7aab83bf5e5b49077e73dd64",
            "it_IT/it_IT.dic",
            "34c3e93595cf3cf5f3afc9bc0d98eea12593750383f1e82ed1d3ca29f9681283",
            "it_IT/README_it_IT.txt",
        ],
    ),
    dictionary(
        "Latvian dictionary",
        "LGPL 2.1",
        "2.0 MB",
        &[
            "lv_LV",
            "2004609",
            "a11f646c6905d6c96f3218ada4a6cf84129c9e6169720ac1a17f1707940a2890",
            "lv_LV/lv_LV.aff",
            "bf7d054e28bc5e44df19410f3ed9d5fd8d6a4d8c051676650388c4e8d65c3148",
            "lv_LV/lv_LV.dic",
            "bb117c0fbd7f57f64170b690285d7df07c2371b578e3b3cd3aa2e1155ef461a0",
            "lv_LV/license.txt",
            "47c1e55d0651aec81734a187b5174638227e0e38b0edf8f96a8a4a3d9b46eed4",
            "lv_LV/README_lv_LV.txt",
        ],
    ),
    dictionary(
        "Lithuanian dictionary",
        "BSD",
        "1.3 MB",
        &[
            "lt",
            "1283037",
            "79c6f8304490d1c8b27ec93e509b2f635d9bb21d45a2d41c15162b18c8ff897c",
            "lt_LT/lt.aff",
            "a751750b040623cf408cf1a3b6f6336141b55ac9519e54068dbeaa52eb395ccd",
            "lt_LT/lt.dic",
            "c5c73b4e3743ed2b959c70e886c4acee20d8654002ccdabac0a51af977ee2a17",
            "lt_LT/COPYING",
            "80b2b37785bab50153753eac04bf2ee368a7baa25bf2bfee6bbd5b556f72e78f",
            "lt_LT/README",
        ],
    ),
    dictionary(
        "Norwegian Bokmål dictionary",
        "GPL 2",
        "9.4 MB",
        &[
            "nb_NO",
            "9375925",
            "b9e828538222b3580d8adb4660d5bae9bc1fbe42e7c21fd3e01970efed96b4f8",
            "no/nb_NO.aff",
            "aadaf9ea6b437b4edada54a2084e1c8dc00029addc6dfb4e15637f8e798dacc1",
            "no/nb_NO.dic",
            "e7431ac20e815b6797369e802f9e4bb1b0082485060d8b096235f035d741bd89",
            "no/COPYING",
            "0fb3b682bbe5fd3fe23a22d26cc7c417115016bb5f40ec4cf5a62aabe6e5c9c9",
            "no/README_NO.txt",
        ],
    ),
    dictionary(
        "Norwegian Nynorsk dictionary",
        "GPL 2",
        "6.5 MB",
        &[
            "nn_NO",
            "6503568",
            "454f0bf09e6581ca8e153c245a6136bec15e954f752d930ad32fedeb012ce5de",
            "no/nn_NO.aff",
            "9173f6b9e943cea8e3a2097b7c1cd67e09a0839cb85dfaad9114d7fc2c313c81",
            "no/nn_NO.dic",
            "e7431ac20e815b6797369e802f9e4bb1b0082485060d8b096235f035d741bd89",
            "no/COPYING",
            "0fb3b682bbe5fd3fe23a22d26cc7c417115016bb5f40ec4cf5a62aabe6e5c9c9",
            "no/README_NO.txt",
        ],
    ),
    dictionary(
        "Persian dictionary",
        "Apache 2.0",
        "2.6 MB",
        &[
            "fa_IR",
            "2582898",
            "cf7cd88fa8658b9c1bae8196b34ee2ff52456f6ce7a44482c1f5063feb6d8768",
            "fa_IR/fa-IR.aff",
            "314f31e059994f26e8016c834b14dfd10f74834b3f623a6040265b8f2a9dddab",
            "fa_IR/fa-IR.dic",
            "7429736f069a84049bcfbee436e5cea3a3fd9b98348d880d9e43ebcf39721989",
            "fa_IR/LICENSE",
            "aa1450d6eab0d140719048e7277204bae086947fe5d8cd834d115c0dd0cf7a81",
            "fa_IR/README_fa_IR.txt",
        ],
    ),
    dictionary(
        "Polish dictionary",
        "GPL 2, LGPL 2.1, MPL 1.1, Apache 2.0 or CC BY 4.0",
        "5.5 MB",
        &[
            "pl_PL",
            "5510231",
            "82973651651aa930335c865b339b98db376ca3dbf3a661b70b9eeb71fdf41dca",
            "pl_PL/pl_PL.aff",
            "c0848440599eb88e5aca500418d5f389e562ec2c157b63dbe39d354658ffba49",
            "pl_PL/pl_PL.dic",
            "e691ed1e79934293b0cd6996a14af1520ff893c02f920c09ed0c90aa5f0a8abc",
            "pl_PL/README_pl_PL.txt",
        ],
    ),
    dictionary(
        "Portuguese (Brazil) dictionary",
        "LGPL 3 and MPL",
        "5.5 MB",
        &[
            "pt_BR",
            "5475296",
            "21d8ad2a769a60e17e2b5ea4ef11d4d593a58b9e2a82d642ef82d6a4c5523865",
            "pt_BR/pt_BR.aff",
            "a38bfb26b68ece2834e79fe83e48d5792652970ace12db89d1b9674bf9933183",
            "pt_BR/pt_BR.dic",
            "bb064f3db7ba5f5536da7d079773f692c5f928822e8aebc3d78259ff6cceb9e5",
            "pt_BR/README_en.txt",
            "9974ce691fdc1fe731717d7a2dc668244405fdc2bf9bf3367eb9b29e85177c88",
            "pt_BR/README_pt_BR.txt",
        ],
    ),
    dictionary(
        "Portuguese (Portugal) dictionary",
        "GPL 2, LGPL 2.1 or MPL 1.1",
        "1.6 MB",
        &[
            "pt_PT",
            "1584002",
            "975a209fcc892cb382fa5f34a28c391a39668661ce373ae071287809c5fcae24",
            "pt_PT/pt_PT.aff",
            "e29ba2d7aa8a2ad43e9cb46ac6473064b661545c87002aea90e18899d98d3cc9",
            "pt_PT/pt_PT.dic",
            "d2c1cfe2e2dd81c651aec3fda5d1b4b4e7679b9e04f8cdc37586e521837384d1",
            "pt_PT/LICENSES.txt",
            "36de7d88a406a4947bf646a64145f00827566808988632e3df969aa95776060c",
            "pt_PT/README_pt_PT.txt",
        ],
    ),
    dictionary(
        "Romanian dictionary",
        "GPL 2, LGPL 2.1 or MPL 1.1",
        "2.3 MB",
        &[
            "ro_RO",
            "2329834",
            "0c83a02f0ac5202c068e60e1aef5ce99e13d7f6c92ae8e68ca8b9e06829edfd1",
            "ro/ro_RO.aff",
            "c26a9356f598a0ae89e7be650f6bdd9ba70acce66b41d7ab14c0c68639b6ed33",
            "ro/ro_RO.dic",
            "854c3b7e6575da37d066d5a09945af336a8ecc62c5e3c1049e97504dc67cbd81",
            "ro/README_EN.txt",
            "2233a3eecf299bc271f1a9f57f0b3198343ad4ab16571d70320133002c51496b",
            "ro/COPYING.GPL",
            "5bbcbb737e60fe9deba08ecbd00920cfcc3403ba2e534c64fdeea49d6bb87509",
            "ro/COPYING.LGPL",
            "53692a2ed6c6a2c6ec9b32dd0b820dfae91e0a1fcdf625ca9ed0bdf8705fcc4f",
            "ro/COPYING.MPL",
        ],
    ),
    dictionary(
        "Russian dictionary",
        "BSD",
        "3.5 MB",
        &[
            "ru_RU",
            "3546313",
            "38ce7d4af78e211e9bafe4bf7e3d6a2c420591136cb738ec6648f8fdf6524cd7",
            "ru_RU/ru_RU.aff",
            "f6047416a0204adbecf3a451b874ec8a97ee37e2cbc714466ef04d8dbcc0d6fc",
            "ru_RU/ru_RU.dic",
            "262af2f6ad70a61e5ee1332ff44fa8ee50edca819cf33207d8ad6ba6a0c9be52",
            "ru_RU/README_ru_RU.txt",
        ],
    ),
    dictionary(
        "Scottish Gaelic dictionary",
        "GPL 3",
        "4.9 MB",
        &[
            "gd_GB",
            "4851089",
            "591010736488b114404561fa54b91fe050dfe112dc9889500f64d7d7f0c2021d",
            "gd_GB/gd_GB.aff",
            "536b17f893b49eff073c99fc0d6fb645129a68d3baf70f447f7f3c33478f0fb0",
            "gd_GB/gd_GB.dic",
            "b47e7e4580183ccfa2b0f527c89594439b289b7a08037ae0a431db515c4e7c7c",
            "gd_GB/LICENSES-en.txt",
            "e8c0d789439f6ff53fa9f48b3873c4e5fd6980a98f0e0ac4e2427a6f3fe3ab2b",
            "gd_GB/README_gd_GB.txt",
        ],
    ),
    dictionary(
        "Serbian dictionary",
        "LGPL 3, MPL 2.0 or GPL 3",
        "6.8 MB",
        &[
            "sr",
            "6780603",
            "068bd94a48136ceb577a5a794097024af6ab7fbd82a6f75cad0531cc3bb92e0a",
            "sr/sr.aff",
            "48f4590eb63c2337a53c5a3b89b9071a80ee0d13d786c639a66744ce53803c20",
            "sr/sr.dic",
            "2a38abe899cefc84dcf40f7f242d36560542bceab062d4bed2da18f1db19c8b1",
            "sr/README.txt",
        ],
    ),
    dictionary(
        "Serbian (Latin) dictionary",
        "LGPL 3, MPL 2.0 or GPL 3",
        "4.5 MB",
        &[
            "sr_Latn",
            "4502843",
            "38b99cae0005ff20b015d829580a0f3533ffabc1f889a54144a74e90069548e6",
            "sr/sr-Latn.aff",
            "f51950195e5bd0aaf155d3488517d4dbc4c8fbc772ecbafbf9131e69a257b1ff",
            "sr/sr-Latn.dic",
            "2a38abe899cefc84dcf40f7f242d36560542bceab062d4bed2da18f1db19c8b1",
            "sr/README.txt",
        ],
    ),
    dictionary(
        "Slovak dictionary",
        "GPL 2, LGPL 2.1 or MPL 1.1",
        "3.7 MB",
        &[
            "sk_SK",
            "3657084",
            "af67bbe8ea9dea74968ec01acd266b3f74177ca087ee6eb7898c576e0aef7a3d",
            "sk_SK/sk_SK.aff",
            "3e3dbd5c6af8431a3a47652c69692f3f86d0cd82deb4418e49a057a33ef56063",
            "sk_SK/sk_SK.dic",
            "dc06f891b13dcb6fe1ede36c0c9020f0e57e6777aca951ecaceefa95a19d7cfc",
            "sk_SK/LICENSE.txt",
            "a36af75654ae6e65614f7821b2c401ea1f3b4adfdcba9b59efcb1a06c96df14d",
            "sk_SK/README_en.txt",
        ],
    ),
    dictionary(
        "Slovenian dictionary",
        "LGPL or GPL",
        "3.0 MB",
        &[
            "sl_SI",
            "2984572",
            "3cb3e84824959928c8004e07b37b9d2bcb84176095f514e134f006dbb14a0beb",
            "sl_SI/sl_SI.aff",
            "e157aabf1a20d21f639d04cf79f019ff1a3eb623c6780a726ffa4293787fa0ab",
            "sl_SI/sl_SI.dic",
            "80e3fb8a78bf7c3cf1c76679ff1f11d4cb100440c9362553636b02edca005eb8",
            "sl_SI/README_sl_SI.txt",
        ],
    ),
    dictionary(
        "Spanish (Argentina) dictionary",
        "GPL 3, LGPL 3 or MPL 1.1",
        "0.9 MB",
        &[
            "es_AR",
            "882950",
            "e9a96514295f8664db270d024c345700ccb9410a384eb71aec0fe5f0931d8c70",
            "es/es_AR.aff",
            "4fe3e193425bb3841ee218d36a9fc95d85b8daa8909363bdbba55a2f9f4e3d1d",
            "es/es_AR.dic",
            "2b70fd5cb8d3b34cc6ae322c969557a2270b99017594addb2531ef5ffd9e1b17",
            "es/LICENSE.md",
            "0b5c39a863ecb61f5c5631ec1cd977667ef9bda6da6f90e80e9fc0edcbfadd97",
            "es/README_hunspell_es.txt",
        ],
    ),
    dictionary(
        "Spanish (Chile) dictionary",
        "GPL 3, LGPL 3 or MPL 1.1",
        "0.9 MB",
        &[
            "es_CL",
            "871569",
            "dc8213bb8fb08e51dd5869b348d873de23f89e3315656396ca3031fe1d7ffcea",
            "es/es_CL.aff",
            "e249a50ed9c9b939801bd2ba12099c9decb59217782c59fc65e7f72831b0b401",
            "es/es_CL.dic",
            "2b70fd5cb8d3b34cc6ae322c969557a2270b99017594addb2531ef5ffd9e1b17",
            "es/LICENSE.md",
            "0b5c39a863ecb61f5c5631ec1cd977667ef9bda6da6f90e80e9fc0edcbfadd97",
            "es/README_hunspell_es.txt",
        ],
    ),
    dictionary(
        "Spanish (Colombia) dictionary",
        "GPL 3, LGPL 3 or MPL 1.1",
        "0.9 MB",
        &[
            "es_CO",
            "915109",
            "243d5dc50b68261dd10118799724beb95a6c19d4f9d6848ebfc977430bf2f8e2",
            "es/es_CO.aff",
            "10f5e38e1c6898194cd860c237b1569725f721eb5eb0705e3a7158c69652c226",
            "es/es_CO.dic",
            "2b70fd5cb8d3b34cc6ae322c969557a2270b99017594addb2531ef5ffd9e1b17",
            "es/LICENSE.md",
            "0b5c39a863ecb61f5c5631ec1cd977667ef9bda6da6f90e80e9fc0edcbfadd97",
            "es/README_hunspell_es.txt",
        ],
    ),
    dictionary(
        "Spanish (Mexico) dictionary",
        "GPL 3, LGPL 3 or MPL 1.1",
        "0.9 MB",
        &[
            "es_MX",
            "887194",
            "d966cb748e4a688ed75ec84b50c0835ac438e5325ee4fce703a093794f9cba7e",
            "es/es_MX.aff",
            "44ce35af220962c68f97962776639bef271f7d90a85ba924b539a36e33315f82",
            "es/es_MX.dic",
            "2b70fd5cb8d3b34cc6ae322c969557a2270b99017594addb2531ef5ffd9e1b17",
            "es/LICENSE.md",
            "0b5c39a863ecb61f5c5631ec1cd977667ef9bda6da6f90e80e9fc0edcbfadd97",
            "es/README_hunspell_es.txt",
        ],
    ),
    dictionary(
        "Spanish (Peru) dictionary",
        "GPL 3, LGPL 3 or MPL 1.1",
        "0.9 MB",
        &[
            "es_PE",
            "879091",
            "d966cb748e4a688ed75ec84b50c0835ac438e5325ee4fce703a093794f9cba7e",
            "es/es_PE.aff",
            "1d810a0a319fee329000538cf4df76621bb71228172558b87490f8b9c19b9d75",
            "es/es_PE.dic",
            "2b70fd5cb8d3b34cc6ae322c969557a2270b99017594addb2531ef5ffd9e1b17",
            "es/LICENSE.md",
            "0b5c39a863ecb61f5c5631ec1cd977667ef9bda6da6f90e80e9fc0edcbfadd97",
            "es/README_hunspell_es.txt",
        ],
    ),
    dictionary(
        "Spanish (Spain) dictionary",
        "GPL 3, LGPL 3 or MPL 1.1",
        "0.9 MB",
        &[
            "es_ES",
            "888797",
            "e73a9bf8e1383f4986a5dc9e2fbed49371c0c61f511c626d15586bd433c1cad9",
            "es/es_ES.aff",
            "6975dddec3d5d2c676069537bc67b4b5f786c65c5d4cf6703a82acf779ac9ec1",
            "es/es_ES.dic",
            "2b70fd5cb8d3b34cc6ae322c969557a2270b99017594addb2531ef5ffd9e1b17",
            "es/LICENSE.md",
            "0b5c39a863ecb61f5c5631ec1cd977667ef9bda6da6f90e80e9fc0edcbfadd97",
            "es/README_hunspell_es.txt",
        ],
    ),
    dictionary(
        "Spanish (United States) dictionary",
        "GPL 3, LGPL 3 or MPL 1.1",
        "0.9 MB",
        &[
            "es_US",
            "871365",
            "674c5a4b4d39fd3b4452f045a4e6e0649db4a2ce23f5903df8c311e21f1a757c",
            "es/es_US.aff",
            "d46932a5c0ec3881fdf265333df4de45a73de51741baedcb5bb54d37b03979c8",
            "es/es_US.dic",
            "2b70fd5cb8d3b34cc6ae322c969557a2270b99017594addb2531ef5ffd9e1b17",
            "es/LICENSE.md",
            "0b5c39a863ecb61f5c5631ec1cd977667ef9bda6da6f90e80e9fc0edcbfadd97",
            "es/README_hunspell_es.txt",
        ],
    ),
    dictionary(
        "Spanish (Venezuela) dictionary",
        "GPL 3, LGPL 3 or MPL 1.1",
        "0.9 MB",
        &[
            "es_VE",
            "868159",
            "d966cb748e4a688ed75ec84b50c0835ac438e5325ee4fce703a093794f9cba7e",
            "es/es_VE.aff",
            "57eb3aa695c24e1f8f469ac86367b952194c08ee25bc2b761ba4681686ccc723",
            "es/es_VE.dic",
            "2b70fd5cb8d3b34cc6ae322c969557a2270b99017594addb2531ef5ffd9e1b17",
            "es/LICENSE.md",
            "0b5c39a863ecb61f5c5631ec1cd977667ef9bda6da6f90e80e9fc0edcbfadd97",
            "es/README_hunspell_es.txt",
        ],
    ),
    dictionary(
        "Swedish (Finland) dictionary",
        "LGPL 3",
        "2.4 MB",
        &[
            "sv_FI",
            "2358681",
            "cf50fb4860a4b839011e08c580459bb45fe018ca5a4e1c3b80ac69d9e47d31a8",
            "sv_SE/dictionaries/sv_FI.aff",
            "3a2ee52ff2d9cbac633cf2400b3a0afef1804d0c75894b273ee18a8fd397b9d3",
            "sv_SE/dictionaries/sv_FI.dic",
            "841736f210169ce2c9c6907c0d88495e6d41ff7d067a3033c56ae1179ce62127",
            "sv_SE/LICENSE_sv_SE.txt",
            "1314b6004bff32053ca25aca5fc419e905d75a6d49f9f9825baf4f02298af6d9",
            "sv_SE/LICENSE_en_US.txt",
        ],
    ),
    dictionary(
        "Swedish (Sweden) dictionary",
        "LGPL 3",
        "4.0 MB",
        &[
            "sv_SE",
            "3958245",
            "97fc1a3cd998f62ba48366ac13398b919a17e991cb69115fa60bb861093406b9",
            "sv_SE/dictionaries/sv_SE.aff",
            "bd44b19cd8c061fb1d2504dc676adc3a68d41a866c99d10c8163fc396049fcad",
            "sv_SE/dictionaries/sv_SE.dic",
            "841736f210169ce2c9c6907c0d88495e6d41ff7d067a3033c56ae1179ce62127",
            "sv_SE/LICENSE_sv_SE.txt",
            "1314b6004bff32053ca25aca5fc419e905d75a6d49f9f9825baf4f02298af6d9",
            "sv_SE/LICENSE_en_US.txt",
        ],
    ),
    dictionary(
        "Turkish dictionary",
        "MPL 2.0",
        "38 MB",
        &[
            "tr_TR",
            "38437686",
            "a04a227b2ee45574000b876a1afa982e3436d49ebb97a7a796ddc5ec0cc8191b",
            "tr_TR/tr_TR.aff",
            "48e5352c5770956b24f355265aef7649b25bcb4d933c0b254ea8b419c241f4bd",
            "tr_TR/tr_TR.dic",
            "3f3d9e0024b1921b067d6f7f88deb4a60cbe7a78e76c64e3f1d7fc3b779b9d04",
            "tr_TR/LICENSE",
            "18750c09a1e666a6d34854b92dfdc0353c3bfe39008b412d539f52821ecdbdec",
            "tr_TR/README.txt",
        ],
    ),
    dictionary(
        "Ukrainian dictionary",
        "MPL 1.1",
        "9.1 MB",
        &[
            "uk_UA",
            "9131445",
            "2219dd15e9802adebc45722c60943b1472640260491af38dd3e43b07e75585e6",
            "uk_UA/uk_UA.aff",
            "2e5a9e67be63bdb089b3459addb5d71113319d13768e277bcae20f3cc1ad5a93",
            "uk_UA/uk_UA.dic",
            "664436fee625b4a3e712483947d1711a2f467670f4c389bcf10abca2a564e1dc",
            "uk_UA/README_uk_UA.txt",
        ],
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_there_is() {
        for (i, Dictionary { code, component }) in ALL.iter().enumerate() {
            let arguments = component.download.as_ref().unwrap().arguments;
            assert!(
                ALL[..i].iter().all(|d| d.code != *code),
                "{code} is there twice"
            );
            assert!(component.name.ends_with(" dictionary"));
            arguments[1].parse::<u64>().unwrap();
            let files: Vec<_> = arguments[2..].chunks(2).collect();
            assert!(files.len() > 2, "{code} has no license");
            for file in &files {
                let [sum, path] = file else {
                    panic!("{code} lacks a path");
                };
                assert!(sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit()));
                let is_plain = |c: char| c.is_ascii_alphanumeric() || "/._-".contains(c);
                assert!(path.chars().all(is_plain) && !path.contains(".."), "{path}");
            }
            assert!(files[0][1].ends_with(".aff") && files[1][1].ends_with(".dic"));
        }
    }

    #[test]
    fn for_the_system() {
        let codes = |languages: &str, installed: &str| {
            let list = |text: &str| {
                text.split_whitespace()
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            };
            let all = suggested(&list(languages), &list(installed));
            let all: Vec<_> = all.into_iter().map(|i| ALL[i].code).collect();
            all.join(" ")
        };
        assert_eq!(codes("de_DE en_US", ""), "de_DE en_US");
        assert_eq!(codes("de_DE en_US", "de_DE_frami"), "en_US");
        assert_eq!(codes("de_LU", ""), "de_AT de_DE de_CH");
        assert_eq!(codes("de_LU", "de_AT"), "");
        assert_eq!(codes("de_AT de", ""), "de_AT de_DE de_CH");
        assert_eq!(codes("fr_CA", ""), "fr");
        assert_eq!(codes("xx_YY", ""), "");
        assert!(is_there("sr", &["sr".into()]) && !is_there("sr", &["sr_Latn".into()]));
    }
}
