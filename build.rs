// Compiles the key classifier's training data into Rust tables, so a run
// does not parse `data/spellr/key_tuner/data.yml` on start-up.
//
// The YAML is parsed with the crate's own `src/yaml.rs`, so the tables hold
// exactly what parsing at run time would. `classifier.rs` in OUT_DIR is
// included by `src/key_tuner.rs`. std only, like the crate.

#[allow(dead_code)]
#[path = "src/yaml.rs"]
mod yaml;

use std::fmt::Write as _;
use std::path::PathBuf;
use yaml::Yaml;

const DATA: &str = "data/spellr/key_tuner/data.yml";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/yaml.rs");
    println!("cargo:rerun-if-changed={DATA}");

    let text = std::fs::read_to_string(DATA).unwrap_or_else(|error| panic!("read {DATA}: {error}"));
    let document = yaml::parse(&text);
    let num_classes = document
        .get(":num_classes")
        .and_then(Yaml::as_i64)
        .unwrap_or(0);
    let classes = document
        .get(":classes")
        .map(Yaml::string_list)
        .unwrap_or_default();
    let all = document.get(":feature_set");

    let mut source = String::new();
    // Trained values, some of which happen to be near constants like SQRT_2.
    writeln!(source, "#[allow(clippy::approx_constant)]").unwrap();
    writeln!(source, "pub static CLASSIFIER: Classifier = Classifier {{").unwrap();
    writeln!(source, "    num_classes: {num_classes},").unwrap();
    writeln!(source, "    classes: &[").unwrap();
    for class_name in &classes {
        writeln!(source, "        ({class_name:?}, &[").unwrap();
        if let Some(Yaml::Map(features)) = all.and_then(|all| all.get(class_name)) {
            for (feature, values) in features {
                let stat = |key: &str| {
                    let value = values.get(key).and_then(Yaml::as_f64).unwrap_or(0.0);
                    assert!(value.is_finite(), "{class_name} {feature} {key} is {value}");
                    value
                };
                // `{:?}` prints the shortest text that parses back to the
                // same `f64`, so the tables are exact.
                writeln!(
                    source,
                    "            ({feature:?}, FeatureStats {{ standard_deviation: {:?}, mean: {:?}, variance: {:?} }}),",
                    stat(":standard_deviation"),
                    stat(":mean"),
                    stat(":variance"),
                )
                .unwrap();
            }
        }
        writeln!(source, "        ]),").unwrap();
    }
    writeln!(source, "    ],").unwrap();
    writeln!(source, "}};").unwrap();

    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR is set"));
    std::fs::write(out_dir.join("classifier.rs"), source).expect("write classifier.rs");
}
