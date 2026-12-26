//! Render a local template for document 1.
use signxline_fonts::Fonts;
use signxline_templates::{Values, parse, render};
use std::{env, error::Error, fs, path::PathBuf};
use time::OffsetDateTime;

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args_os().skip(1).map(PathBuf::from).collect();
    let [template, values, out] = args.as_slice() else {
        return Err("Usage: render TEMPLATE VALUES OUT_DIR".into());
    };
    let template = parse(&fs::read(template)?).map_err(|p| format!("{p:?}"))?;
    let values: Values = serde_json::from_slice(&fs::read(values)?)?;
    let filled = template.fill(&values).map_err(|p| format!("{p:?}"))?;
    let result = render(&filled, &Fonts::load(None)?, OffsetDateTime::now_utc())?;
    fs::create_dir_all(out)?;
    fs::write(out.join("document.pdf"), &result.pdf)?;
    fs::write(
        out.join("tabs.json"),
        serde_json::to_vec_pretty(&result.tabs_json("1"))?,
    )?;
    Ok(())
}
