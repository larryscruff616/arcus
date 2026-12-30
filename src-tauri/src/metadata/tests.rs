use super::*;

#[test]
fn cleans_game_titles() {
    assert_eq!(
        clean_game_title("Batman™: Arkham City - Game of the Year Edition"),
        "Batman: Arkham City"
    );
    assert_eq!(clean_game_title("Control Ultimate Edition"), "Control");
    assert_eq!(
        clean_game_title("Resident Evil 2 (USA) [!]"),
        "Resident Evil 2"
    );
    assert_eq!(clean_game_title("Alone in the Dark"), "Alone in the Dark");
}

#[test]
fn extracts_release_year() {
    assert_eq!(extract_year_from_str("Apr 10, 2020"), Some(2020));
    assert_eq!(extract_year_from_str("1992-05-01"), Some(1992));
    assert_eq!(extract_year_from_str("Coming soon"), None);
}

#[test]
fn normalizes_steam_controller_support_to_two_values() {
    let full_cat = serde_json::json!({
        "categories": [{ "id": 28, "description": "Full controller support" }]
    });
    assert_eq!(parse_steam_controller_support(&full_cat), "controller");

    let partial_cat = serde_json::json!({
        "categories": [{ "id": 18, "description": "Partial Controller Support" }]
    });
    assert_eq!(parse_steam_controller_support(&partial_cat), "controller");

    let legacy_full = serde_json::json!({ "controller_support": "full" });
    assert_eq!(parse_steam_controller_support(&legacy_full), "controller");

    let legacy_partial = serde_json::json!({ "controller_support": "partial" });
    assert_eq!(parse_steam_controller_support(&legacy_partial), "controller");

    let none_cat = serde_json::json!({
        "categories": [{ "id": 2, "description": "Single-player" }]
    });
    assert_eq!(parse_steam_controller_support(&none_cat), "km_only");

    let empty = serde_json::json!({});
    assert_eq!(parse_steam_controller_support(&empty), "km_only");
}

#[test]
fn parses_launchbox_search_and_detail_html() {
    let search_html = r#"
        <div class="games-grid">
            <a class="list-item" href="/games/details/12345-hollow-knight">Hollow Knight</a>
            <a class="list-item" href="/games/details/12345-hollow-knight">Duplicate</a>
            <a class="list-item" href="/games/details/99999-silksong">Silksong</a>
        </div>
    "#;
    let urls = parse_launchbox_search_results(search_html);
    assert_eq!(urls.len(), 2);
    assert_eq!(
        urls[0],
        "https://gamesdb.launchbox-app.com/games/details/12345-hollow-knight"
    );

    let detail_html = r#"
        <html>
            <head><meta property="og:title" content="Hollow Knight" /></head>
            <body>
                <h1>Hollow Knight</h1>
                <div class="overview">Forge your own path in Hollow Knight!</div>
                <table>
                    <tr><td class="row-header">Release Date</td><td>February 24, 2017</td></tr>
                    <tr><td class="row-header">Developers</td><td>Team Cherry</td></tr>
                    <tr><td class="row-header">Publishers</td><td>Team Cherry</td></tr>
                    <tr><td class="row-header">Series</td><td>Hollow Knight</td></tr>
                </table>
                <img alt="Hollow Knight - Box - Front" src="https://images.launchbox-app.com/poster-1.jpg" />
                <img alt="Hollow Knight - Fanart - Background" src="https://images.launchbox-app.com/hero-1.jpg" />
                <img alt="Hollow Knight - Clear Logo" src="https://images.launchbox-app.com/logo-1.png" />
                <img alt="Hollow Knight - Icon" src="https://images.launchbox-app.com/icon-1.png" />
            </body>
        </html>
    "#;
    let (meta, art) = parse_launchbox_detail_page(detail_html, &urls[0]);
    assert_eq!(meta.title.as_deref(), Some("Hollow Knight"));
    assert_eq!(meta.source, "launchbox");
    assert_eq!(meta.external_id.as_deref(), Some("12345"));
    assert_eq!(meta.release_year, Some(2017));
    assert_eq!(meta.developer.as_deref(), Some("Team Cherry"));
    assert_eq!(meta.publisher.as_deref(), Some("Team Cherry"));
    assert_eq!(meta.franchise_name.as_deref(), Some("Hollow Knight"));
    assert_eq!(
        meta.description.as_deref(),
        Some("Forge your own path in Hollow Knight!")
    );
    assert_eq!(art.posters.len(), 1);
    assert_eq!(art.posters[0].source, "launchbox");
    assert_eq!(art.heroes.len(), 1);
    assert_eq!(art.logos.len(), 1);
    assert!(art.icons.is_empty());
    assert_eq!(meta.icon_url, None);
}

#[test]
fn matches_titles_strictly() {
    assert!(is_title_match("Fallout New Vegas", "Fallout: New Vegas"));
    assert!(is_title_match("Ratchet & Clank", "Ratchet and Clank"));
    assert!(is_title_match("Resident Evil 2 (USA) [!]", "Resident Evil 2"));
    assert!(is_title_match("Batman™: Arkham City", "Batman: Arkham City"));

    assert!(!is_title_match("Silent Hill 2", "Silent Hill 3"));
    assert!(!is_title_match("God of War", "God of War II"));
    assert!(!is_title_match("Metal Gear Solid 2", "Metal Gear Solid 3"));
    assert!(!is_title_match("Persona 3", "Persona 3 Reload"));
    assert!(!is_title_match("Resident Evil 2", "Resident Evil 2 Remake"));
    assert!(!is_title_match("The Witcher 3 Wild Hunt", "The Witcher 3"));
    assert!(!is_title_match(
        "Batman™: Arkham City - Game of the Year Edition",
        "Batman: Arkham City"
    ));
    assert!(!is_title_match("Control Ultimate Edition", "Control"));
    assert!(!is_title_match("Xbox360BackwardCompat", "Caromble!"));
    assert!(!is_title_match("Deus Ex", "Caromble!"));
    assert!(!is_title_match("Fallout", "Fallout Shelter"));
    assert!(!is_title_match("", "Hades"));
    assert!(!is_title_match("Hades", ""));
}

#[test]
fn removes_gog_description_promo_banners() {
    let html = r#"
        <a href="https://gog.com/promo"><img src="https://items.gog.com/promobanners/banner.jpg" /></a>
        <hr/>
        <br>
        <p>Actual game description here.</p>
    "#;
    let cleaned = strip_html_tags(&remove_gog_description_promos(html));
    assert_eq!(cleaned, "Actual game description here.");

    let winter = r#"<div><img src="https://items.gog.com/winter/sale.png"></div><p>Winter RPG.</p>"#;
    assert_eq!(strip_html_tags(&remove_gog_description_promos(winter)), "Winter RPG.");

    let normal = r#"<a href="https://example.com"><img src="https://example.com/art.jpg"></a><p>Keep me.</p>"#;
    assert!(strip_html_tags(&remove_gog_description_promos(normal)).contains("Keep me."));
}

#[test]
fn parses_gog_productcard_data_block() {
    let html_with_marker = r#"
        <script>
            window.productcardData = {
                "cardProduct": {
                    "id": 1207658886,
                    "boxArtImage": "https://images.gog-statics.com/boxart.jpg",
                    "galaxyBackgroundImage": "https://images.gog-statics.com/bg.jpg",
                    "developers": [{"name": "BioWare"}]
                }
            };
            window.activeFeatures = [];
        </script>
    "#;
    let parsed = parse_gog_productcard_data(html_with_marker).expect("should parse cardProduct");
    assert_eq!(
        parsed.get("boxArtImage").and_then(|v| v.as_str()),
        Some("https://images.gog-statics.com/boxart.jpg")
    );
    assert_eq!(
        parsed.pointer("/developers/0/name").and_then(|v| v.as_str()),
        Some("BioWare")
    );

    let html_balanced = r#"
        <script>
            window.productcardData = {"cardProduct": {"title": "Test {Game}", "boxArtImage": "https://example.com/box.jpg"}};
        </script>
    "#;
    let parsed2 = parse_gog_productcard_data(html_balanced).expect("should parse balanced JSON");
    assert_eq!(parsed2.get("title").and_then(|v| v.as_str()), Some("Test {Game}"));
}

#[test]
fn strips_trademark_and_copyright_symbols() {
    assert_eq!(strip_trademark_symbols("DOOM® Eternal™"), "DOOM Eternal");
    assert_eq!(strip_trademark_symbols("Game© 2024℠"), "Game 2024");
    assert_eq!(
        strip_trademark_symbols("Title (TM)   Edition (r)  (C)"),
        "Title Edition"
    );
    assert_eq!(strip_trademark_symbols("  Hollow   Knight  "), "Hollow Knight");
    assert_eq!(strip_trademark_symbols("(tm)(R)(c)"), "");
}

#[test]
fn parses_gog_features_for_controller_support() {
    let embedded_obj = serde_json::json!({
        "_embedded": {
            "features": [
                { "id": "single", "name": "Single-player" },
                { "id": "controller_support", "name": "Controller support" }
            ]
        }
    });
    assert_eq!(
        parse_gog_features_controller_support(&embedded_obj),
        Some("controller".to_string())
    );

    let top_level_slug = serde_json::json!({
        "features": [{ "slug": "full-controller-support", "name": "Gamepad" }]
    });
    assert_eq!(
        parse_gog_features_controller_support(&top_level_slug),
        Some("controller".to_string())
    );

    let string_arr = serde_json::json!({
        "features": ["single_player", "Controller Support"]
    });
    assert_eq!(
        parse_gog_features_controller_support(&string_arr),
        Some("controller".to_string())
    );

    let no_controller = serde_json::json!({
        "_embedded": {
            "features": [{ "id": "cloud_saves", "name": "Cloud saves" }]
        }
    });
    assert_eq!(parse_gog_features_controller_support(&no_controller), None);
    assert_eq!(parse_gog_features_controller_support(&serde_json::json!({})), None);
}

#[test]
fn normalizes_release_dates_to_iso() {
    assert_eq!(
        normalize_release_date_iso("2011-05-17T00:00:00+02:00"),
        Some("2011-05-17".to_string())
    );
    assert_eq!(
        normalize_release_date_iso("2011-05-17"),
        Some("2011-05-17".to_string())
    );
    assert_eq!(
        normalize_release_date_iso("2011.05.17"),
        Some("2011-05-17".to_string())
    );
    assert_eq!(
        normalize_release_date_iso("2011/5/7"),
        Some("2011-05-07".to_string())
    );
    assert_eq!(
        normalize_release_date_iso("May 17, 2011"),
        Some("2011-05-17".to_string())
    );
    assert_eq!(
        normalize_release_date_iso("17 May 2011"),
        Some("2011-05-17".to_string())
    );
    assert_eq!(
        normalize_release_date_iso("Apr 10, 2020"),
        Some("2020-04-10".to_string())
    );
    assert_eq!(normalize_release_date_iso(""), None);
    assert_eq!(normalize_release_date_iso("Coming soon"), None);
    assert_eq!(normalize_release_date_iso("2011-13-01"), None);
    assert_eq!(normalize_release_date_iso("2011-05-32"), None);
}

#[test]
fn parses_pcgw_controller_support_values() {
    for positive in ["true", "yes", "partial", "native", "limited", "full", "Full", "YES"] {
        let mut m = serde_json::Map::new();
        m.insert("Controller support".to_string(), serde_json::json!(positive));
        assert_eq!(parse_pcgw_controller_row(&m), Some("controller".to_string()));
    }

    let mut neg = serde_json::Map::new();
    neg.insert("Full controller support".to_string(), serde_json::json!("false"));
    neg.insert("Controller support".to_string(), serde_json::json!("no"));
    assert_eq!(parse_pcgw_controller_row(&neg), Some("km_only".to_string()));

    let empty = serde_json::Map::new();
    assert_eq!(parse_pcgw_controller_row(&empty), None);
}

#[test]
fn collect_igdb_franchise_options_deduplicates() {
    let g = IgdbGame {
        id: 42,
        name: Some("Batman: Arkham City".to_string()),
        summary: None,
        first_release_date: None,
        collection: Some(IgdbNamed {
            id: 1,
            name: Some("  Batman: Arkham ".to_string()),
        }),
        collections: Some(vec![
            IgdbNamed {
                id: 1,
                name: Some("batman: arkham".to_string()),
            },
            IgdbNamed {
                id: 2,
                name: Some("   ".to_string()),
            },
            IgdbNamed {
                id: 3,
                name: Some("DC Superheroes".to_string()),
            },
        ]),
        franchises: Some(vec![
            IgdbNamed {
                id: 10,
                name: Some("Batman".to_string()),
            },
            IgdbNamed {
                id: 11,
                name: Some("BATMAN".to_string()),
            },
            IgdbNamed {
                id: 12,
                name: None,
            },
        ]),
        involved_companies: None,
        cover: None,
        artworks: None,
        screenshots: None,
        version_parent: None,
        category: None,
        game_type: None,
    };
    assert_eq!(
        collect_igdb_franchise_options(&g),
        vec![
            "Batman: Arkham".to_string(),
            "DC Superheroes".to_string(),
            "Batman".to_string(),
        ]
    );
}

#[test]
fn pick_best_igdb_game_prefers_earliest_release_and_base_entry() {
    let make_game = |id: u64, ts: Option<i64>, version_parent: Option<u64>| IgdbGame {
        id,
        name: Some("Silent Hill 2".to_string()),
        summary: None,
        first_release_date: ts,
        collection: None,
        collections: None,
        franchises: None,
        involved_companies: None,
        cover: None,
        artworks: None,
        screenshots: None,
        version_parent,
        category: None,
        game_type: None,
    };

    // 2024-10-08 vs 2001-09-24
    let remake_2024 = make_game(2024, Some(1_728_345_600), None);
    let original_2001_port = make_game(2002, Some(1_001_289_600), Some(2001));
    let original_2001 = make_game(2001, Some(1_001_289_600), None);
    let undated = make_game(9999, None, None);

    let games = vec![undated, remake_2024, original_2001_port, original_2001];
    // REQ-01: Store/PC game matches release_year first; ROM / unknown year picks earliest base entry.
    assert_eq!(pick_best_igdb_game(&games, Some(2024)).map(|g| g.id), Some(2024));
    assert_eq!(
        pick_best_igdb_game_with_rule(&games, Some(2024), true).map(|g| g.id),
        Some(2001)
    );
    assert_eq!(pick_best_igdb_game(&games, None).map(|g| g.id), Some(2001));
}

#[test]
fn rank_search_results_prioritizes_exact_base_earliest_match() {
    let make = |id: &str, title: &str, date: Option<&str>, year: Option<i32>| {
        MetadataSearchResult {
            source: "igdb".to_string(),
            external_id: id.to_string(),
            title: title.to_string(),
            release_date: date.map(String::from),
            release_year: year,
            developer: None,
            publisher: None,
            description: None,
            franchise_name: None,
            external_franchise_id: None,
            controller_support: None,
            cover_url: None,
            cover_thumb_url: None,
            hero_url: None,
            logo_url: None,
            icon_url: None,
            franchise_options: Vec::new(),
        }
    };

    let mut results = vec![
        make("other", "Welcome to Silent Hill", Some("2005-01-01"), Some(2005)),
        make("downpour", "Silent Hill: Downpour", Some("2012-03-13"), Some(2012)),
        make("mobile2", "Silent Hill: Mobile 2", Some("2008-09-01"), Some(2008)),
        make("remake", "Silent Hill", Some("2025-05-01"), Some(2025)),
        make("variant", "Silent Hill", Some("1999-01-31"), Some(1999)),
        make("orig", "Silent Hill", Some("1999-01-31"), Some(1999)),
    ];
    let mut is_variant_ids = std::collections::HashSet::new();
    is_variant_ids.insert("variant".to_string());

    rank_search_results("Silent Hill", &mut results, &is_variant_ids);
    let ids: Vec<&str> = results.iter().map(|r| r.external_id.as_str()).collect();
    assert_eq!(
        ids,
        vec!["orig", "remake", "variant", "mobile2", "downpour", "other"]
    );
}

#[test]
fn matches_titles_ignoring_diacritics_and_special_characters() {
    assert!(is_title_match("Pokemon", "Pokémon"));
    assert!(is_title_match("Pokemon Emerald", "Pokémon: Emerald"));
    assert!(is_title_match("Okami", "Ōkami"));
    assert!(is_title_match("Brutal Legend", "Brütal Legend"));
    assert!(is_title_match("Assassins Creed", "Assassin's Creed"));
    assert!(is_title_match("Assassins Creed", "Assassin’s Creed"));
    assert!(is_title_match("Silent Hill Downpour", "Silent Hill: Downpour"));
    assert!(!is_title_match("Resident Evil 2", "Resident Evil 3"));

    assert_eq!(fold_diacritics("Café Ōkami Brütal æ Æ œ Œ ß þ Þ"), "Cafe Okami Brutal ae AE oe OE ss th TH");
    assert_eq!(
        simplify_search_query("Tom Clancy's Splinter Cell: Chaos Theory!"),
        "Tom Clancys Splinter Cell Chaos Theory"
    );
    assert_eq!(simplify_search_query("Pokémon™: Emerald"), "Pokemon Emerald");
}

#[test]
fn rank_search_results_places_accented_exact_match_first() {
    let make = |id: &str, title: &str, year: Option<i32>| MetadataSearchResult {
        source: "igdb".to_string(),
        external_id: id.to_string(),
        title: title.to_string(),
        release_date: None,
        release_year: year,
        developer: None,
        publisher: None,
        description: None,
        franchise_name: None,
        external_franchise_id: None,
        controller_support: None,
        cover_url: None,
        cover_thumb_url: None,
        hero_url: None,
        logo_url: None,
        icon_url: None,
        franchise_options: Vec::new(),
    };

    let mut results = vec![
        make("other", "Learn to Play Pokémon", Some(2015)),
        make("spinoff", "Pokémon Snap", Some(1999)),
        make("exact", "Pokémon", Some(1996)),
    ];

    rank_search_results("pokemon", &mut results, &std::collections::HashSet::new());
    let ids: Vec<&str> = results.iter().map(|r| r.external_id.as_str()).collect();
    assert_eq!(ids, vec!["exact", "spinoff", "other"]);
}

#[test]
fn sgdb_game_deserializes_with_and_without_release_date() {
    let with_date: SgdbGame = serde_json::from_str(
        r#"{"id": 12345, "name": "Resident Evil 2", "release_date": 1548374400}"#,
    )
    .expect("deserialize with release_date");
    assert_eq!(with_date.id, 12345);
    assert_eq!(with_date.name.as_deref(), Some("Resident Evil 2"));
    assert_eq!(with_date.release_date, Some(1548374400));
    let year = with_date
        .release_date
        .and_then(|ts| DateTime::<Utc>::from_timestamp(ts, 0))
        .map(|dt| dt.year());
    assert_eq!(year, Some(2019));

    let without_date: SgdbGame =
        serde_json::from_str(r#"{"id": 67890, "name": "Resident Evil 2"}"#)
            .expect("deserialize without release_date");
    assert_eq!(without_date.id, 67890);
    assert_eq!(without_date.release_date, None);
}

#[tokio::test]
async fn fetch_steamgriddb_artwork_rejects_invalid_game_ids() {
    assert!(fetch_steamgriddb_artwork_by_game_id("").await.is_err());
    assert!(fetch_steamgriddb_artwork_by_game_id("   ").await.is_err());
    assert!(fetch_steamgriddb_artwork_by_game_id("abc").await.is_err());
    assert!(fetch_steamgriddb_artwork_by_game_id("123abc").await.is_err());
    assert!(fetch_steamgriddb_artwork_by_game_id("-42").await.is_err());
}

#[test]
fn resolves_per_field_artwork_providers_and_deduplicates() {
    let route = crate::models::SourceMetadataRoute {
        primary: "steam".to_string(),
        fallback: Some("igdb".to_string()),
        artwork: "same".to_string(),
        cover_artwork: Some("steamgriddb".to_string()),
        hero_artwork: Some("steamgriddb".to_string()),
        logo_artwork: None,
    };
    let (cover, hero, logo) = resolve_artwork_field_providers(&route);
    assert_eq!(cover, "steamgriddb");
    assert_eq!(hero, "steamgriddb");
    assert_eq!(logo, "steamgriddb");
    assert_eq!(
        unique_artwork_providers_to_fetch(&cover, &hero, &logo, Some("steam")),
        vec!["steamgriddb".to_string()]
    );

    let route_none_logo = crate::models::SourceMetadataRoute {
        primary: "gog".to_string(),
        fallback: Some("steam".to_string()),
        artwork: "gog".to_string(),
        cover_artwork: None,
        hero_artwork: Some("igdb".to_string()),
        logo_artwork: Some("none".to_string()),
    };
    let (cover2, hero2, logo2) = resolve_artwork_field_providers(&route_none_logo);
    assert_eq!(cover2, "gog");
    assert_eq!(hero2, "igdb");
    assert_eq!(logo2, "none");
    assert_eq!(
        unique_artwork_providers_to_fetch(&cover2, &hero2, &logo2, Some("gog")),
        vec!["igdb".to_string()]
    );
}

#[test]
fn pcgw_escapes_cargo_values_and_formats_wiki_urls() {
    assert_eq!(
        escape_cargo_value(r"Assassin's Creed\Test"),
        r"Assassin''s Creed\\Test"
    );
    assert_eq!(
        format_pcgw_wiki_url("The Witcher 3: Wild Hunt"),
        Some("https://www.pcgamingwiki.com/wiki/The_Witcher_3%3A_Wild_Hunt".to_string())
    );
    assert_eq!(
        format_pcgw_wiki_url("Assassin's Creed II"),
        Some("https://www.pcgamingwiki.com/wiki/Assassin%27s_Creed_II".to_string())
    );
    assert_eq!(format_pcgw_wiki_url("   "), None);
}

#[test]
fn pcgw_cargo_rows_and_search_match_disambiguate_by_year() {
    let rows = vec![
        serde_json::json!({
            "title": {
                "_pageName": "Prey (2006)",
                "Released": "July 11, 2006"
            }
        }),
        serde_json::json!({
            "title": {
                "_pageName": "Prey (2017)",
                "Released": "May 5, 2017"
            }
        }),
    ];
    assert_eq!(
        extract_pcgw_page_from_cargo_rows(&rows, Some(2017)),
        Some("Prey (2017)".to_string())
    );
    assert_eq!(
        extract_pcgw_page_from_cargo_rows(&rows, Some(2006)),
        Some("Prey (2006)".to_string())
    );
    assert_eq!(
        extract_pcgw_page_from_cargo_rows(&rows, None),
        Some("Prey (2006)".to_string())
    );

    let search_results = vec![
        serde_json::json!({ "title": "Resident Evil 2 Remake" }),
        serde_json::json!({ "title": "Resident Evil 3" }),
        serde_json::json!({ "title": "Resident Evil 2 (1998)" }),
        serde_json::json!({ "title": "Resident Evil 2 (2019)" }),
    ];
    assert_eq!(
        select_pcgw_search_match("Resident Evil 2", &search_results, Some(2019)),
        Some("Resident Evil 2 (2019)".to_string())
    );
    assert_eq!(
        select_pcgw_search_match("Resident Evil 2", &search_results, Some(1998)),
        Some("Resident Evil 2 (1998)".to_string())
    );

    let unrelated = vec![
        serde_json::json!({ "title": "Doom II" }),
        serde_json::json!({ "title": "Doom Eternal" }),
    ];
    assert_eq!(select_pcgw_search_match("Doom", &unrelated, None), None);

    let accented = vec![serde_json::json!({ "title": "Ōkami" })];
    assert_eq!(
        select_pcgw_search_match("Okami", &accented, None),
        Some("Ōkami".to_string())
    );
}

#[test]
fn pcgw_extracts_spaced_page_name_and_sgdb_rejects_unrelated_hits() {
    let rows = vec![serde_json::json!({
        "title": {
            " pageName": "Hades II",
            "Released": "September 25, 2025"
        }
    })];
    assert_eq!(
        extract_pcgw_page_from_cargo_rows(&rows, Some(2025)),
        Some("Hades II".to_string())
    );

    let unrelated_sgdb = vec![
        SgdbGame {
            id: 1001,
            name: Some("Completely Different Game".to_string()),
            release_date: None,
        },
        SgdbGame {
            id: 1002,
            name: Some("Hades II".to_string()),
            release_date: None,
        },
    ];
    assert_eq!(select_sgdb_match_id("Hades", &unrelated_sgdb), None);

    let matching_sgdb = vec![
        SgdbGame {
            id: 2001,
            name: Some("Hades: Soundtrack".to_string()),
            release_date: None,
        },
        SgdbGame {
            id: 2002,
            name: Some("Hades".to_string()),
            release_date: None,
        },
    ];
    assert_eq!(select_sgdb_match_id("Hades", &matching_sgdb), Some(2002));
}

#[test]
fn validates_calendar_dates_in_normalize_release_date_iso() {
    assert_eq!(normalize_release_date_iso("2024-02-29"), Some("2024-02-29".to_string()));
    assert_eq!(normalize_release_date_iso("2023-02-29"), None);
    assert_eq!(normalize_release_date_iso("2024-02-31"), None);
    assert_eq!(normalize_release_date_iso("2024-04-31"), None);
    assert_eq!(normalize_release_date_iso("April 31, 2024"), None);
    assert_eq!(normalize_release_date_iso("29 Feb 2023"), None);
}

#[test]
fn html_unescape_and_strip_html_tags_handle_entities_and_blocks() {
    assert_eq!(html_unescape("It&#8217;s &#x2019;cool&#x2019; &amp; &apos;ok&apos;"), "It\u{2019}s \u{2019}cool\u{2019} & 'ok'");
    let raw = r#"<style>body{color:red}</style><script>alert(1)</script><p><b>S</b>uper<br>Mario</p>"#;
    assert_eq!(strip_html_tags(raw), "Super Mario");
}

#[test]
fn is_title_match_supports_roman_arabic_and_year_tags() {
    assert!(is_title_match("DOOM 2", "DOOM II"));
    assert!(is_title_match("Final Fantasy 7", "Final Fantasy VII"));
    assert!(is_title_match("Resident Evil 2", "Resident Evil 2 (2019)"));
    assert!(!is_title_match("DOOM 2", "DOOM III"));
    assert!(!is_title_match("God of War", "God of War II"));
    assert_eq!(simplify_search_query("S.T.A.L.K.E.R.: Shadow of Chernobyl"), "STALKER Shadow of Chernobyl");
    assert_eq!(
        clean_game_title("Game (Rev A) (En,Fr,De) (Beta) (Demo) (NTSC-U) - Digital Deluxe Edition"),
        "Game"
    );
}

#[test]
fn gog_game_store_url_requires_segment_boundary() {
    assert_eq!(
        extract_gog_game_store_url("https://www.gog.com/en/game/the_witcher_3"),
        Some("https://www.gog.com/en/game/the_witcher_3".to_string())
    );
    assert_eq!(
        extract_gog_game_store_url("https://www.gog.com/endgame/foo"),
        None
    );
    assert_eq!(extract_gog_game_store_url("not-a-url"), None);
    assert_eq!(
        normalize_gog_img("//images.gog-statics.com/abc_{formatter}.{ext}"),
        "https://images.gog-statics.com/abc.jpg"
    );
    assert!(is_rejected_gog_icon_url("https://images.gog-statics.com/game_icon.png"));
}

#[test]
fn igdb_empty_franchise_falls_through_to_valid_collection_or_franchise() {
    let g = IgdbGame {
        id: 7,
        name: Some("Test Game".to_string()),
        summary: None,
        first_release_date: None,
        version_parent: None,
        category: None,
        game_type: None,
        collection: Some(IgdbNamed {
            id: 1,
            name: Some("   ".to_string()),
        }),
        collections: Some(vec![
            IgdbNamed {
                id: 2,
                name: Some("".to_string()),
            },
            IgdbNamed {
                id: 3,
                name: Some("Valid Collection".to_string()),
            },
        ]),
        franchises: Some(vec![IgdbNamed {
            id: 9,
            name: Some("Valid Franchise".to_string()),
        }]),
        involved_companies: None,
        cover: None,
        artworks: None,
        screenshots: None,
    };
    assert_eq!(
        extract_igdb_franchise(&g),
        (Some("Valid Collection".to_string()), Some("igdb_col_3".to_string()))
    );
}

#[test]
fn sgdb_portrait_filter_and_year_selection() {
    let portrait = ArtworkCandidate {
        url: "https://example.com/p.jpg".to_string(),
        thumb_url: None,
        width: Some(600),
        height: Some(900),
        source: "steamgriddb".to_string(),
    };
    let landscape = ArtworkCandidate {
        url: "https://example.com/l.jpg".to_string(),
        thumb_url: None,
        width: Some(920),
        height: Some(430),
        source: "steamgriddb".to_string(),
    };
    let unknown = ArtworkCandidate {
        url: "https://example.com/u.jpg".to_string(),
        thumb_url: None,
        width: None,
        height: None,
        source: "steamgriddb".to_string(),
    };
    assert!(is_portrait_candidate(&portrait));
    assert!(!is_portrait_candidate(&landscape));
    assert!(!is_portrait_candidate(&unknown));

    let sgdb_games = vec![
        SgdbGame {
            id: 10,
            name: Some("Resident Evil 2".to_string()),
            release_date: Some(1_548_374_400), // 2019
        },
        SgdbGame {
            id: 20,
            name: Some("Resident Evil 2".to_string()),
            release_date: Some(885_340_800), // 1998
        },
    ];
    assert_eq!(select_sgdb_match_id_with_year("Resident Evil 2", &sgdb_games, Some(2019)), Some(10));
    assert_eq!(select_sgdb_match_id_with_year("Resident Evil 2", &sgdb_games, None), Some(20));
}

#[test]
fn rank_search_results_tier2_uses_word_boundaries() {
    let make = |id: &str, title: &str, year: Option<i32>| MetadataSearchResult {
        source: "igdb".to_string(),
        external_id: id.to_string(),
        title: title.to_string(),
        release_date: None,
        release_year: year,
        developer: None,
        publisher: None,
        description: None,
        franchise_name: None,
        external_franchise_id: None,
        controller_support: None,
        cover_url: None,
        cover_thumb_url: None,
        hero_url: None,
        logo_url: None,
        icon_url: None,
        franchise_options: Vec::new(),
    };

    let mut results = vec![
        make("witcher", "The Witcher 3", Some(2015)),
        make("take_it", "Take It Easy", Some(2020)),
        make("exact", "It", Some(2017)),
    ];
    rank_search_results("It", &mut results, &std::collections::HashSet::new());
    let ids: Vec<&str> = results.iter().map(|r| r.external_id.as_str()).collect();
    assert_eq!(ids, vec!["exact", "take_it", "witcher"]);
}

#[test]
fn launchbox_dedups_by_numeric_id_and_excludes_back_cover() {
    let html = r#"
        <a href="/games/details/12345-hollow-knight">A</a>
        <a href="/games/details/12345-hollow-knight-alt">B</a>
        <a href="/games/details/67890-other">C</a>
    "#;
    let urls = parse_launchbox_search_results(html);
    assert_eq!(urls.len(), 2);

    let detail = r#"
        <h1>Test Game</h1>
        <img alt="Test Game - Back Cover" src="https://images.launchbox-app.com/back.jpg" />
        <img alt="Test Game - Box - Front" src="https://images.launchbox-app.com/front.jpg" />
    "#;
    let (_meta, art) = parse_launchbox_detail_page(detail, "https://gamesdb.launchbox-app.com/games/details/1");
    assert_eq!(art.posters.len(), 1);
    assert_eq!(art.posters[0].url, "https://images.launchbox-app.com/front.jpg");
}

#[test]
fn req01_year_match_rule_across_all_6_providers() {
    // 1. Shared helper semantics
    assert!(year_match_sort_key(Some(2016), false, Some(2016))
        < year_match_sort_key(Some(2017), false, Some(2016)));
    assert!(year_match_sort_key(Some(2017), false, Some(2016))
        < year_match_sort_key(None, false, Some(2016)));
    assert!(year_match_sort_key(None, false, Some(2016))
        < year_match_sort_key(Some(1993), false, Some(2016)));
    // ROMs always prefer earliest release regardless of target_year
    assert!(year_match_sort_key(Some(1993), true, Some(2016))
        < year_match_sort_key(Some(2016), true, Some(2016)));
    assert!(year_match_sort_key(Some(1993), true, None)
        < year_match_sort_key(None, true, None));

    // 2. IGDB
    let igdb_games = vec![
        IgdbGame {
            id: 1993,
            name: Some("DOOM".to_string()),
            summary: None,
            first_release_date: Some(755_481_600), // 1993-12-10
            version_parent: None,
            category: Some(0),
            game_type: None,
            collection: None,
            collections: None,
            franchises: None,
            involved_companies: None,
            cover: None,
            artworks: None,
            screenshots: None,
        },
        IgdbGame {
            id: 2016,
            name: Some("DOOM".to_string()),
            summary: None,
            first_release_date: Some(1_463_097_600), // 2016-05-13
            version_parent: None,
            category: Some(0),
            game_type: None,
            collection: None,
            collections: None,
            franchises: None,
            involved_companies: None,
            cover: None,
            artworks: None,
            screenshots: None,
        },
        IgdbGame {
            id: 2016_99,
            name: Some("DOOM".to_string()),
            summary: None,
            first_release_date: Some(1_463_097_600), // 2016-05-13 DLC
            version_parent: None,
            category: Some(1),
            game_type: None,
            collection: None,
            collections: None,
            franchises: None,
            involved_companies: None,
            cover: None,
            artworks: None,
            screenshots: None,
        },
    ];
    assert_eq!(pick_best_igdb_game_with_rule(&igdb_games, Some(2016), false).map(|g| g.id), Some(2016));
    assert_eq!(pick_best_igdb_game_with_rule(&igdb_games, Some(2016), true).map(|g| g.id), Some(1993));
    assert_eq!(pick_best_igdb_game_with_rule(&igdb_games, None, false).map(|g| g.id), Some(1993));

    // 3. LaunchBox
    let make_lb = |id: &str, year: i32, date: &str| {
        (
            FetchedMetadata {
                title: Some("DOOM".to_string()),
                external_id: Some(id.to_string()),
                release_year: Some(year),
                release_date: Some(date.to_string()),
                source: "launchbox".to_string(),
                ..Default::default()
            },
            ArtworkCandidates::default(),
        )
    };
    let lb_matches = vec![make_lb("old", 1993, "1993-12-10"), make_lb("new", 2016, "2016-05-13")];
    assert_eq!(
        pick_best_launchbox_match(lb_matches.clone(), Some(2016), false)
            .and_then(|(m, _)| m.external_id),
        Some("new".to_string())
    );
    assert_eq!(
        pick_best_launchbox_match(lb_matches, Some(2016), true)
            .and_then(|(m, _)| m.external_id),
        Some("old".to_string())
    );

    // 4. GOG
    let gog_products = vec![
        serde_json::json!({"id": "1", "title": "DOOM", "productType": "game", "releaseDate": "1993-12-10"}),
        serde_json::json!({"id": "2", "title": "DOOM", "productType": "game", "releaseDate": "2016-05-13"}),
    ];
    assert_eq!(
        pick_best_gog_product(&gog_products, "DOOM", Some(2016), false)
            .and_then(|v| v.get("id").and_then(|i| i.as_str()).map(String::from)),
        Some("2".to_string())
    );
    assert_eq!(
        pick_best_gog_product(&gog_products, "DOOM", Some(2016), true)
            .and_then(|v| v.get("id").and_then(|i| i.as_str()).map(String::from)),
        Some("1".to_string())
    );

    // 5. SteamGridDB
    let sgdb_games = vec![
        SgdbGame { id: 1, name: Some("Silent Hill 2".to_string()), release_date: Some(1_001_289_600) }, // 2001
        SgdbGame { id: 2, name: Some("Silent Hill 2".to_string()), release_date: Some(1_728_345_600) }, // 2024
    ];
    assert_eq!(select_sgdb_match_id_with_rule("Silent Hill 2", &sgdb_games, Some(2024), false), Some(2));
    assert_eq!(select_sgdb_match_id_with_rule("Silent Hill 2", &sgdb_games, Some(2024), true), Some(1));

    // 6. Steam title fallback
    let steam_cands = vec![
        ("2280".to_string(), Some(1993), Some("1993-12-10".to_string())),
        ("379720".to_string(), Some(2016), Some("2016-05-13".to_string())),
    ];
    assert_eq!(pick_best_steam_app_by_year(&steam_cands, Some(2016), false), Some("379720".to_string()));
    assert_eq!(pick_best_steam_app_by_year(&steam_cands, Some(2016), true), Some("2280".to_string()));

    // 7. PCGamingWiki (META-10 strict conflict rejection + REQ-01 ROM earliest)
    let pcgw_search = vec![
        serde_json::json!({"title": "DOOM (1993)"}),
        serde_json::json!({"title": "DOOM (2016)"}),
    ];
    assert_eq!(select_pcgw_search_match_with_rule("DOOM", &pcgw_search, Some(2016), false), Some("DOOM (2016)".to_string()));
    assert_eq!(select_pcgw_search_match_with_rule("DOOM", &pcgw_search, Some(2015), false), Some("DOOM (2016)".to_string())); // ±1 allowed
    assert_eq!(select_pcgw_search_match_with_rule("DOOM", &pcgw_search, Some(2024), false), None); // explicit conflict rejected
    assert_eq!(select_pcgw_search_match_with_rule("DOOM", &pcgw_search, Some(2016), true), Some("DOOM (1993)".to_string())); // ROM earliest

    let pcgw_rows = vec![
        serde_json::json!({"title": {"Page": "Alone in the Dark (1992)", "Released": "1992-06-01"}}),
    ];
    assert_eq!(extract_pcgw_page_from_cargo_rows_with_rule(&pcgw_rows, Some(2024), false), None);
    assert_eq!(extract_pcgw_page_from_cargo_rows_with_rule(&pcgw_rows, Some(1993), false), Some("Alone in the Dark (1992)".to_string()));
    assert_eq!(extract_pcgw_page_from_cargo_rows_with_rule(&pcgw_rows, Some(2024), true), Some("Alone in the Dark (1992)".to_string()));
}

#[test]
fn meta02_06_09_11_13_14_15_18_27_and_emu20_regressions() {
    // META-02: escape backslash first, then quotes, replace CR/LF with spaces
    assert_eq!(
        escape_igdb_query("A\\B \"C\"\r\nD"),
        "A\\\\B \\\"C\\\"  D"
    );

    // META-06: keep leading <a>/<div> with promo img when it also has non-tag text
    let mixed = r#"<div><img src="https://items.gog.com/promobanners/x.jpg"/>Important game text!</div>"#;
    assert_eq!(strip_html_tags(&remove_gog_description_promos(mixed)), "Important game text!");

    // META-09: strip "<game title> - " prefix and prefer box-front before fanart
    let detail = r#"
        <h1>Background Wars</h1>
        <img alt="Background Wars - Box - Front" src="https://images.launchbox-app.com/box.jpg" />
        <img alt="Background Wars - Fanart - Background" src="https://images.launchbox-app.com/fan.jpg" />
        <div class="overview"><div class="inner">Nested paragraph</div> trailing text.</div>
        <table><tr><td class="row-header">Release Date</td><td>Coming soon</td></tr>
        <tr><td class="row-header">Developers</td><td>   </td></tr></table>
    "#;
    let (meta, art) = parse_launchbox_detail_page(detail, "https://gamesdb.launchbox-app.com/games/details/99");
    assert_eq!(art.posters.len(), 1);
    assert_eq!(art.posters[0].url, "https://images.launchbox-app.com/box.jpg");
    assert_eq!(art.heroes.len(), 1);
    assert_eq!(art.heroes[0].url, "https://images.launchbox-app.com/fan.jpg");
    // META-15: balanced nested div overview
    assert_eq!(meta.description.as_deref(), Some("Nested paragraph trailing text."));
    // META-13: unparseable release date normalized to None
    assert_eq!(meta.release_date, None);
    // META-18: whitespace-only developer normalized to None
    assert_eq!(meta.developer, None);

    // META-14: brace-balanced extraction runs before window.activeFeatures search
    let card_html = r#"<script>window.productcardData = {"cardProduct":{"id":42,"title":"Test"}}; var note = "window.activeFeatures";</script>"#;
    let parsed = parse_gog_productcard_data(card_html).expect("should parse despite trailing marker string");
    assert_eq!(parsed.get("id").and_then(|v| v.as_i64()), Some(42));

    // META-11: secret hash differentiates secrets
    assert_ne!(hash_secret("secret_a"), hash_secret("secret_b"));

    // META-27b: &amp; is decoded in single pass without double-unescaping
    assert_eq!(html_unescape("&amp;lt;tag&amp;gt; &apos;hi&apos;"), "&lt;tag&gt; 'hi'");

    // EMU-20: metadata.rs must NOT strip (Deluxe), (Enhanced Edition), (World Warrior), (Pt. 2)
    assert_eq!(clean_game_title("Game (Deluxe)"), "Game (Deluxe)");
    assert_eq!(clean_game_title("Game (Enhanced Edition)"), "Game (Enhanced Edition)");
    assert_eq!(clean_game_title("Street Fighter (World Warrior)"), "Street Fighter (World Warrior)");
    assert_eq!(clean_game_title("Story (Pt. 2)"), "Story (Pt. 2)");
}

#[test]
fn meta02_normalize_exact_title_collapses_dotted_acronyms() {
    assert_eq!(
        normalize_exact_title("S.T.A.L.K.E.R.: Shadow of Chernobyl"),
        "stalker shadow of chernobyl"
    );
    assert_eq!(
        simplify_search_query("S.T.A.L.K.E.R.: Call of Pripyat"),
        "STALKER Call of Pripyat"
    );
    assert_eq!(
        normalize_exact_title("S.T.A.L.K.E.R."),
        normalize_exact_title("STALKER")
    );
}

#[test]
fn meta03_preserves_unicode_combining_marks() {
    // Japanese NFD katakana "ガ" = U+30AB ('カ') + U+3099 (combining dakuten, \p{M}).
    let nfd_ga = "カ\u{3099}";
    assert_eq!(simplify_search_query(nfd_ga), nfd_ga);
    assert_eq!(normalize_exact_title(nfd_ga), nfd_ga);
}

#[test]
fn meta09_launchbox_year_only_and_month_year_fallback() {
    let html_year = r#"
        <h1>Old Game</h1>
        <table><tr><td class="row-header">Release Date</td><td>1998</td></tr></table>
    "#;
    let (meta_year, _) =
        parse_launchbox_detail_page(html_year, "https://gamesdb.launchbox-app.com/games/details/10");
    assert_eq!(meta_year.release_date, None);
    assert_eq!(meta_year.release_year, Some(1998));

    let html_month_year = r#"
        <h1>Old Game</h1>
        <table><tr><td class="row-header">Release Date</td><td>May 1998</td></tr></table>
    "#;
    let (meta_my, _) =
        parse_launchbox_detail_page(html_month_year, "https://gamesdb.launchbox-app.com/games/details/11");
    assert_eq!(meta_my.release_date, None);
    assert_eq!(meta_my.release_year, Some(1998));
}

#[test]
fn meta10_gog_screenshot_url_normalization() {
    assert_eq!(
        normalize_gog_img("//images.gog-statics.com/shot_{formatter}.{ext}"),
        "https://images.gog-statics.com/shot.jpg"
    );
    assert_eq!(
        normalize_gog_img("https://images.gog-statics.com/shot/{formatter}.{ext}"),
        "https://images.gog-statics.com/shot/ggvgm.jpg"
    );
}

#[test]
fn meta13_resolve_artwork_field_providers_honors_none_for_logo() {
    let route = crate::models::SourceMetadataRoute {
        primary: "steam".to_string(),
        fallback: None,
        artwork: "none".to_string(),
        cover_artwork: None,
        hero_artwork: None,
        logo_artwork: None,
    };
    let (cover, hero, logo) = resolve_artwork_field_providers(&route);
    assert_eq!(cover, "none");
    assert_eq!(hero, "none");
    assert_eq!(logo, "none");

    // Explicit logo override still wins over route.artwork == "none".
    let route_override = crate::models::SourceMetadataRoute {
        logo_artwork: Some("steamgriddb".to_string()),
        ..route
    };
    let (_, _, logo2) = resolve_artwork_field_providers(&route_override);
    assert_eq!(logo2, "steamgriddb");
}

#[test]
fn meta14_normalize_release_date_iso_strict_separators_and_trailing_text() {
    assert_eq!(normalize_release_date_iso("2020-05-17"), Some("2020-05-17".to_string()));
    assert_eq!(normalize_release_date_iso("2020/05/17"), Some("2020-05-17".to_string()));
    assert_eq!(normalize_release_date_iso("2020.05.17"), Some("2020-05-17".to_string()));
    assert_eq!(normalize_release_date_iso("2020-05/17"), None);
    assert_eq!(normalize_release_date_iso("2024-03-15 garbage"), None);
    assert_eq!(
        normalize_release_date_iso("2024-03-15T12:30:00Z"),
        Some("2024-03-15".to_string())
    );
    assert_eq!(
        normalize_release_date_iso("2024-03-15 12:30:00+00:00"),
        Some("2024-03-15".to_string())
    );
    assert_eq!(
        normalize_release_date_iso("2024-03-15 12:30:00 UTC"),
        Some("2024-03-15".to_string())
    );
}

#[test]
fn meta15_html_unescape_uppercase_hex_and_typographic_entities() {
    assert_eq!(html_unescape("&#X41;&#x42;"), "AB");
    assert_eq!(
        html_unescape("&lsquo;a&rsquo; &ldquo;b&rdquo; &ndash; &mdash; &hellip;"),
        "\u{2018}a\u{2019} \u{201C}b\u{201D} \u{2013} \u{2014} \u{2026}"
    );
}
