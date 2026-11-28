use crate::app::{mod_sources, AppState};
use scraper::{Html, Selector};
use serde::Serialize;
use serde_json::{json, Value};
use tauri::State;
use std::time::Duration;

#[derive(Serialize)]
pub struct Card {
    name: String,
    image: String,
    author: String,
    url: String,
}

fn graphql(agent: &ureq::Agent, query: &str, variables: Value) -> Result<Value, String> {
    let mut response = agent.post("https://api.nexusmods.com/v2/graphql")
        .send_json(json!({"query":query,"variables":variables})).map_err(|e| e.to_string())?;
    let body: Value = response.body_mut().read_json().map_err(|e| e.to_string())?;
    if body.get("errors").is_some() { return Err("Nexus Mods could not load this list.".into()); }
    Ok(body["data"].clone())
}

fn nexus(agent: &ureq::Agent, title: &str, library: &str) -> Result<Vec<Card>, String> {
    let known = library.strip_prefix("https://www.nexusmods.com/games/").and_then(|s| s.strip_suffix("/mods"));
    let domain = match known {
        Some(d) => d.to_owned(),
        None => {
            let data = graphql(agent, "query($name:String!){games(filter:{name:[{value:$name,op:EQUALS}]},count:5){nodes{name domainName}}}", json!({"name":title}))?;
            let found = data["games"]["nodes"].as_array().into_iter().flatten().find(|g|
                g["name"].as_str().is_some_and(|name| hilt_core::trainers::normalize(name) == hilt_core::trainers::normalize(title)));
            let Some(d) = found.and_then(|g| g["domainName"].as_str()) else { return Ok(Vec::new()) };
            d.to_owned()
        }
    };
    let data = graphql(agent, "query($domain:String!){mods(filter:{gameDomainName:[{value:$domain,op:EQUALS}]},sort:{updatedAt:{direction:DESC}},count:12){nodes{modId name author thumbnailUrl}}}", json!({"domain":domain}))?;
    let nodes = data["mods"]["nodes"].as_array().ok_or("Missing Nexus Mods results.")?;
    Ok(nodes.iter().filter_map(|m| Some(Card {
        name: m["name"].as_str()?.to_owned(), author: m["author"].as_str().unwrap_or("").into(),
        image: m["thumbnailUrl"].as_str().unwrap_or("").into(),
        url: format!("https://www.nexusmods.com/{domain}/mods/{}", m["modId"].as_u64()?),
    })).collect())
}

fn gta(agent: &ureq::Agent, library: &str) -> Result<Vec<Card>, String> {
    let mut response = agent.get(library).call().map_err(|e| e.to_string())?;
    let html = response.body_mut().read_to_string().map_err(|e| e.to_string())?;
    let document = Html::parse_document(&html);
    let links = Selector::parse(".file-list-obj a.preview").unwrap();
    let image = Selector::parse("img").unwrap();
    let base = tauri::Url::parse(library).map_err(|e| e.to_string())?;
    let cards: Vec<_> = document.select(&links).take(12).filter_map(|a| {
        let url = base.join(a.attr("href")?).ok()?;
        if url.origin() != base.origin() { return None; }
        Some(Card { name: a.attr("title")?.into(), author: String::new(), url: url.into(),
            image: a.select(&image).next().and_then(|i| i.attr("src")).unwrap_or("").into() })
    }).collect();
    if cards.is_empty() { return Err("GTA5-Mods did not return a mod list.".into()); }
    Ok(cards)
}

#[tauri::command]
pub async fn game_mod_feed(st: State<'_, AppState>, id: String, source: String) -> Result<Vec<Card>, String> {
    let game = st.game(&id)?;
    let library = mod_sources(&game).into_iter().find(|s| s.key == source).ok_or("Unknown library.")?;
    tauri::async_runtime::spawn_blocking(move || {
        let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(12))).build().into();
        match library.key {
            "gta5" => gta(&agent, &library.url),
            "nexus" => nexus(&agent, &game.name, &library.url),
            _ => Ok(Vec::new()),
        }
    }).await.map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "queries live mod libraries"]
    fn live_game_specific_cards() {
        let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(15))).build().into();
        for (title, domain) in [("Grand Theft Auto V Legacy", "gta5"), ("Stardew Valley", "stardewvalley")] {
            let cards = nexus(&agent, title, "https://www.nexusmods.com/games").unwrap();
            assert!(!cards.is_empty());
            assert!(cards.iter().all(|c| c.url.starts_with(&format!("https://www.nexusmods.com/{domain}/mods/"))));
        }
        assert!(!gta(&agent, "https://www.gta5-mods.com/all").unwrap().is_empty());
    }
}
