use laravel::Application;
use laravel::config::Env;
use laravel::http::client;
use serde_json::{Value, json};
use whatsapp_for_laravel_rust::{
    ButtonHeader, Contact, ContactAddress, ContactOrganization, Error, ListSection, MediaId,
    MediaSource, Message, MessageId, WhatsAppServiceProvider, whatsapp,
};

const URL: &str = "https://graph.facebook.com/v27.0/106540352242922/messages";
const RECIPIENT: &str = "5492641234567";
const TARGET: &str = "wamid.HBgLMTY1MDM4Nzk0MzkV";
const MEDIA_ID: &str = "1013859600285441";

fn app() -> Application {
    Application::configure()
        .replace_env(Env::from_iter([
            ("WHATSAPP_ACCESS_TOKEN", "test-bearer-fictional"),
            ("WHATSAPP_PHONE_NUMBER_ID", "106540352242922"),
            ("WHATSAPP_API_VERSION", "v27.0"),
        ]))
        .with_providers(|providers| {
            providers.add(WhatsAppServiceProvider);
        })
        .create()
}

#[laravel::test(app = app)]
async fn rich_media_sends_a_single_exclusive_id_or_url_and_supported_attributes() {
    let http = client::fake()
        .with(URL, json!({"messages": [{"id": "wamid.accepted"}]}))
        .prevent_stray_requests();
    let whatsapp = whatsapp().await.unwrap();
    let id = MediaId::new(MEDIA_ID).unwrap();
    let image = "https://example.test/media/flower.jpg";
    let video = "https://example.test/media/clip.mp4";
    let audio = "https://example.test/media/voice.ogg";
    let document = "https://example.test/media/invoice.pdf";
    let sticker = "https://example.test/media/sticker.webp";
    let messages: [(Message, &str, Value); 10] = [
        (
            Message::image(&id).caption("A flower").into(),
            "image",
            json!({"id": MEDIA_ID, "caption": "A flower"}),
        ),
        (
            Message::image_url(image).into(),
            "image",
            json!({"link": image}),
        ),
        (
            Message::video(&id).caption("A clip").into(),
            "video",
            json!({"id": MEDIA_ID, "caption": "A clip"}),
        ),
        (
            Message::video_url(video).into(),
            "video",
            json!({"link": video}),
        ),
        (Message::audio(&id).into(), "audio", json!({"id": MEDIA_ID})),
        (
            Message::audio_url(audio).voice(true).into(),
            "audio",
            json!({"link": audio, "voice": true}),
        ),
        (
            Message::document(&id)
                .filename("invoice.pdf")
                .caption("Your invoice")
                .into(),
            "document",
            json!({"id": MEDIA_ID, "filename": "invoice.pdf", "caption": "Your invoice"}),
        ),
        (
            Message::document_url(document).into(),
            "document",
            json!({"link": document}),
        ),
        (Message::sticker(&id), "sticker", json!({"id": MEDIA_ID})),
        (
            Message::sticker_url(sticker),
            "sticker",
            json!({"link": sticker}),
        ),
    ];
    for (message, _, _) in &messages {
        whatsapp
            .to(RECIPIENT)
            .reply_to(TARGET)
            .send(message.clone())
            .await
            .unwrap();
    }
    http.assert_sent_count(messages.len());
    for (request, (message, kind, expected)) in http.sent().iter().zip(messages) {
        let data = request.data();
        assert_eq!(data["type"], kind);
        assert_eq!(data[kind], expected);
        assert_eq!(data["context"], json!({"message_id": TARGET}));
        assert_eq!(data["to"], RECIPIENT);
        assert_eq!(message.is_image(), kind == "image");
    }
}

#[laravel::test(app = app)]
async fn locations_contacts_and_reactions_follow_the_cloud_payloads() {
    let http = client::fake()
        .with(URL, json!({"messages": [{"id": "wamid.accepted"}]}))
        .prevent_stray_requests();
    let whatsapp = whatsapp().await.unwrap();
    let contact = Contact::new("Barbara J. Johnson")
        .first_name("Barbara")
        .last_name("Johnson")
        .phone("+16505551234")
        .email("barbara@example.test")
        .birthday("2000-02-29")
        .url("https://example.test")
        .address(ContactAddress {
            street: Some("1 Lucky Shrub Way".to_owned()),
            city: Some("Palo Alto".to_owned()),
            kind: Some("WORK".to_owned()),
            ..ContactAddress::default()
        })
        .organization(ContactOrganization {
            company: Some("Lucky Shrub".to_owned()),
            title: Some("Lead Counsel".to_owned()),
            ..ContactOrganization::default()
        });
    let target = MessageId::new(TARGET).unwrap();
    let emoji = "👩🏽‍💻";
    let messages: [(Message, &str, Value); 4] = [
        (
            Message::location(-31.5375, -68.5364)
                .name("Main office")
                .address("San Juan, Argentina")
                .into(),
            "location",
            json!({"latitude": -31.5375, "longitude": -68.5364, "name": "Main office", "address": "San Juan, Argentina"}),
        ),
        (
            Message::contacts([
                contact,
                Contact::new("Customer Support"),
                Contact::new("Pepe").phone("+5492641234567"),
                Contact::new("Dr Lee").last_name("Lee"),
            ]),
            "contacts",
            json!([
                {
                    "name": {"formatted_name": "Barbara J. Johnson", "first_name": "Barbara", "last_name": "Johnson"},
                    "phones": [{"phone": "+16505551234"}],
                    "emails": [{"email": "barbara@example.test"}],
                    "birthday": "2000-02-29",
                    "addresses": [{"street": "1 Lucky Shrub Way", "city": "Palo Alto", "type": "WORK"}],
                    "org": {"company": "Lucky Shrub", "title": "Lead Counsel"},
                    "urls": [{"url": "https://example.test"}]
                },
                {"name": {"formatted_name": "Customer Support", "first_name": "Customer Support"}},
                {"name": {"formatted_name": "Pepe", "first_name": "Pepe"}, "phones":[{"phone":"+5492641234567"}]},
                {"name": {"formatted_name": "Dr Lee", "last_name": "Lee"}}
            ]),
        ),
        (
            Message::reaction(target.clone(), emoji).into(),
            "reaction",
            json!({"message_id": TARGET, "emoji": emoji}),
        ),
        (
            Message::remove_reaction(target).into(),
            "reaction",
            json!({"message_id": TARGET, "emoji": ""}),
        ),
    ];
    for (message, _, _) in &messages {
        whatsapp.to(RECIPIENT).send(message.clone()).await.unwrap();
    }
    http.assert_sent_count(messages.len());
    for (request, (_, kind, expected)) in http.sent().iter().zip(messages) {
        let data = request.data();
        assert_eq!(data["type"], kind);
        assert_eq!(data[kind], expected);
    }
}

#[laravel::test(app = app)]
async fn supported_interactive_payloads_match_cloud_service_messages() {
    let http = client::fake()
        .with(URL, json!({"messages": [{"id": "wamid.accepted"}]}))
        .prevent_stray_requests();
    let whatsapp = whatsapp().await.unwrap();
    let id = MediaId::new(MEDIA_ID).unwrap();
    let buttons = Message::buttons("Hi Pablo! Do you need to reschedule?")
        .header(ButtonHeader::image(&id))
        .footer("Choose an option.")
        .button("change-button", "Change")
        .button("cancel-button", "Cancel");
    let list = Message::list("Which shipping option do you prefer?", "Shipping options")
        .header("Choose shipping")
        .footer("Lucky Shrub")
        .section(ListSection::new("Priority").row(
            "priority_express",
            "Priority Mail Express",
            "Next day to 2 days",
        ))
        .section(ListSection::new("Other").row_without_description("pickup", "Pickup"));
    let request_location = Message::request_location("Please share your pickup location");
    for message in [buttons.into(), list.into(), request_location] {
        whatsapp.to(RECIPIENT).send(message).await.unwrap();
    }
    http.assert_sent_count(3);
    let payloads: Vec<_> = http.sent().iter().map(client::Request::data).collect();
    assert!(
        payloads
            .iter()
            .all(|payload| payload["type"] == "interactive")
    );
    assert_eq!(
        payloads[0]["interactive"],
        json!({
            "type": "button",
            "body": {"text": "Hi Pablo! Do you need to reschedule?"},
            "header": {"type": "image", "image": {"id": MEDIA_ID}},
            "footer": {"text": "Choose an option."},
            "action": {"buttons": [
                {"type": "reply", "reply": {"id": "change-button", "title": "Change"}},
                {"type": "reply", "reply": {"id": "cancel-button", "title": "Cancel"}}
            ]}
        })
    );
    assert_eq!(
        payloads[1]["interactive"],
        json!({
            "type": "list",
            "body": {"text": "Which shipping option do you prefer?"},
            "header": {"type": "text", "text": "Choose shipping"},
            "footer": {"text": "Lucky Shrub"},
            "action": {
                "button": "Shipping options",
                "sections": [
                    {"title": "Priority", "rows": [{"id": "priority_express", "title": "Priority Mail Express", "description": "Next day to 2 days"}]},
                    {"title": "Other", "rows": [{"id": "pickup", "title": "Pickup"}]}
                ]
            }
        })
    );
    assert_eq!(
        payloads[2]["interactive"],
        json!({
            "type": "location_request_message",
            "body": {"text": "Please share your pickup location"},
            "action": {"name": "send_location"}
        })
    );
}

#[laravel::test(app = app)]
async fn invalid_non_interactive_payloads_do_not_start_a_request() {
    let http = client::fake().prevent_stray_requests();
    let whatsapp = whatsapp().await.unwrap();
    let target = MessageId::new(TARGET).unwrap();
    let mut invalid: Vec<Message> = vec![
        Message::image_url("file:///image.jpg").into(),
        Message::document_url("https://user:secret@example.test/invoice.pdf").into(),
        Message::image_url("https://example.test/media.jpg")
            .caption("é".repeat(1025))
            .into(),
        Message::document_url("https://example.test/invoice.pdf")
            .filename("bad\nname")
            .into(),
        Message::contacts([]),
        Message::contacts([Contact::new("  ")]),
        Message::contacts([Contact::new("").first_name("Pepe")]),
        Message::contacts([Contact::new("Pepe"), Contact::new("Lee").last_name(" ")]),
        Message::contacts([Contact::new("Lee").first_name("").last_name("Lee")]),
        Message::contacts([Contact::new("A person").birthday("1900-02-29")]),
        Message::contacts([Contact::new("A person").email(" ")]),
        Message::contacts(std::iter::repeat_n(Contact::new("A person"), 258)),
    ];
    for (latitude, longitude) in [
        (90.1, 0.0),
        (-90.1, 0.0),
        (0.0, 180.1),
        (0.0, -180.1),
        (f64::NAN, 0.0),
        (0.0, f64::INFINITY),
    ] {
        invalid.push(Message::location(latitude, longitude).into());
    }
    for emoji in ["", "👍👍", "a", "👍 ", "1"] {
        invalid.push(Message::reaction(target.clone(), emoji).into());
    }
    for message in invalid {
        let error = whatsapp.to(RECIPIENT).send(message).await.unwrap_err();
        assert!(matches!(error, Error::InvalidMessage(_)), "{error}");
    }
    http.assert_sent_count(0);
}

#[laravel::test(app = app)]
async fn invalid_interactive_payloads_do_not_start_a_request() {
    let http = client::fake().prevent_stray_requests();
    let whatsapp = whatsapp().await.unwrap();
    let mut crowded = ListSection::new("Eleven options");
    for index in 0..10 {
        crowded = crowded.row_without_description(index.to_string(), "Title");
    }
    let button = || Message::buttons("Body").button("id", "Title");
    let section = || ListSection::new("Section").row_without_description("id", "Title");
    let invalid: Vec<Message> = vec![
        Message::buttons("Empty action").into(),
        Message::buttons(" ").button("id", "Title").into(),
        Message::buttons("a".repeat(1025))
            .button("id", "Title")
            .into(),
        button()
            .button("id2", "Next")
            .button("id3", "Third")
            .button("id4", "Fourth")
            .into(),
        button().header("a".repeat(61)).into(),
        button()
            .header(ButtonHeader::document(MediaSource::url(
                "file:///document.pdf",
            )))
            .into(),
        button().footer("a".repeat(61)).into(),
        button().button(" id2", "Next").into(),
        button().button("a".repeat(257), "Next").into(),
        button().button("id2", "a".repeat(21)).into(),
        button().button("id", "Next").into(),
        button().button("id2", "Title").into(),
        Message::list("Body", "Label").into(),
        Message::list("a".repeat(4097), "Label")
            .section(section())
            .into(),
        Message::list("Body", "a".repeat(21))
            .section(section())
            .into(),
        Message::list("Body", "Label")
            .header("a".repeat(61))
            .section(section())
            .into(),
        Message::list("Body", "Label")
            .footer("a".repeat(61))
            .section(section())
            .into(),
        Message::list("Body", "Label")
            .section(ListSection::new("Blank"))
            .section(section())
            .into(),
        Message::list("Body", "Label")
            .section(crowded)
            .section(section())
            .into(),
        Message::list("Body", "Label")
            .section(section())
            .section(ListSection::new("Duplicate ID").row_without_description("id", "Other"))
            .into(),
        Message::list("Body", "Label")
            .section(ListSection::new("a".repeat(25)).row_without_description("id", "Title"))
            .into(),
        Message::list("Body", "Label")
            .section(ListSection::new("Section").row_without_description("a".repeat(201), "Title"))
            .into(),
        Message::list("Body", "Label")
            .section(ListSection::new("Section").row_without_description("id", "a".repeat(25)))
            .into(),
        Message::list("Body", "Label")
            .section(ListSection::new("Section").row("id", "Title", "a".repeat(73)))
            .into(),
        Message::request_location("a".repeat(1025)),
    ];
    for message in invalid {
        let error = whatsapp.to(RECIPIENT).send(message).await.unwrap_err();
        assert!(matches!(error, Error::InvalidMessage(_)), "{error}");
    }
    http.assert_sent_count(0);
}

#[laravel::test(app = app)]
async fn documented_boundaries_and_video_document_button_headers_are_accepted() {
    let http = client::fake()
        .with(URL, json!({"messages": [{"id": "wamid.accepted"}]}))
        .prevent_stray_requests();
    let whatsapp = whatsapp().await.unwrap();
    let id = MediaId::new(MEDIA_ID).unwrap();
    let mut section = ListSection::new("a".repeat(24));
    for index in 0..10 {
        section = section.row(format!("{index:0200}"), "a".repeat(24), "a".repeat(72));
    }
    let valid: Vec<Message> = vec![
        Message::location(-90.0, 180.0).into(),
        Message::location(90.0, -180.0).into(),
        Message::buttons("a".repeat(1024))
            .header("a".repeat(60))
            .footer("a".repeat(60))
            .button("a".repeat(256), "a".repeat(20))
            .into(),
        Message::buttons("Body")
            .header(ButtonHeader::video(&id))
            .button("watch", "Watch")
            .into(),
        Message::buttons("Body")
            .header(ButtonHeader::document(&id))
            .button("open", "Open")
            .into(),
        Message::list("a".repeat(4096), "a".repeat(20))
            .section(section)
            .into(),
        Message::request_location("a".repeat(1024)),
    ];
    let count = valid.len();
    for message in valid {
        whatsapp.to(RECIPIENT).send(message).await.unwrap();
    }
    http.assert_sent_count(count);
    let requests = http.sent();
    assert_eq!(
        requests[3].data()["interactive"]["header"],
        json!({"type": "video", "video": {"id": MEDIA_ID}})
    );
    assert_eq!(
        requests[4].data()["interactive"]["header"],
        json!({"type": "document", "document": {"id": MEDIA_ID}})
    );
}

#[laravel::test(app = app)]
async fn commerce_sends_use_the_selected_phone_without_catalog_lookups() {
    use whatsapp_for_laravel_rust::{
        ButtonParameter, CatalogId, ProductRetailerId, ProductSection,
    };
    let http = client::fake()
        .with(URL, json!({"messages":[{"id":"wamid.accepted"}]}))
        .prevent_stray_requests();
    let client = whatsapp().await.unwrap();
    let cat = CatalogId::new("1234").unwrap();
    let sku = ProductRetailerId::new("SKU-100").unwrap();
    let section = ProductSection::new("Plants").product(sku.clone());
    let messages: [Message; 5] = [
        Message::product(cat.clone(), sku.clone()).into(),
        Message::products(cat)
            .header("Shop")
            .body("Pick")
            .section(section.clone())
            .into(),
        Message::catalog("See our catalog")
            .thumbnail(sku.clone())
            .into(),
        Message::template("special", "en_US")
            .button(
                0,
                ButtonParameter::Products {
                    thumbnail_product_retailer_id: sku.clone(),
                    sections: vec![section],
                },
            )
            .into(),
        Message::template("catalog", "en_US")
            .button(0, ButtonParameter::Catalog(sku))
            .into(),
    ];
    for message in messages {
        client.to(RECIPIENT).send(message).await.unwrap();
    }
    http.assert_sent_count(5);
    let requests = http.sent();
    let sections = json!([{"title":"Plants","product_items":[{"product_retailer_id":"SKU-100"}]}]);
    assert_eq!(
        requests[0].data()["interactive"],
        json!({"type":"product","action":{"catalog_id":"1234","product_retailer_id":"SKU-100"}})
    );
    assert_eq!(
        requests[1].data()["interactive"],
        json!({"type":"product_list","header":{"type":"text","text":"Shop"},"body":{"text":"Pick"},"action":{"catalog_id":"1234","sections":sections}})
    );
    assert_eq!(
        requests[2].data()["interactive"],
        json!({"type":"catalog_message","body":{"text":"See our catalog"},"action":{"name":"catalog_message","parameters":{"thumbnail_product_retailer_id":"SKU-100"}}})
    );
    assert_eq!(
        requests[3].data()["template"]["components"][0],
        json!({"type":"button","index":0,"sub_type":"mpm","parameters":[{"type":"action","action":{"thumbnail_product_retailer_id":"SKU-100","sections":sections}}]})
    );
    assert_eq!(
        requests[4].data()["template"]["components"][0]["sub_type"],
        "CATALOG"
    );
}

#[laravel::test(app = app)]
async fn flow_messages_keep_launch_actions_and_targets_exclusive() {
    use whatsapp_for_laravel_rust::{ButtonParameter, FlowId};
    let http = client::fake()
        .with(URL, json!({"messages":[{"id":"wamid.accepted"}]}))
        .prevent_stray_requests();
    let client = whatsapp().await.unwrap();
    client
        .to(RECIPIENT)
        .send(
            Message::flow(FlowId::new("8765").unwrap())
                .body("Feedback")
                .cta("Go")
                .draft()
                .token("opaque")
                .navigate_with("START", json!({"day":1})),
        )
        .await
        .unwrap();
    client
        .to(RECIPIENT)
        .send(
            Message::flow_named("feedback")
                .body("Feedback")
                .cta("Go")
                .navigate("OLD")
                .data_exchange(),
        )
        .await
        .unwrap();
    client
        .to(RECIPIENT)
        .send(Message::template("feedback", "en_US").button(
            0,
            ButtonParameter::Flow {
                flow_token: "opaque".into(),
                flow_action_data: None,
            },
        ))
        .await
        .unwrap();
    let requests = http.sent();
    assert_eq!(
        requests[0].data()["interactive"],
        json!({"type":"flow","body":{"text":"Feedback"},"action":{"name":"flow","parameters":{"flow_id":"8765","flow_message_version":"3","mode":"draft","flow_cta":"Go","flow_token":"opaque","flow_action":"navigate","flow_action_payload":{"screen":"START","data":{"day":1}}}}})
    );
    assert_eq!(
        requests[1].data()["interactive"]["action"]["parameters"],
        json!({"flow_name":"feedback","flow_message_version":"3","mode":"published","flow_cta":"Go","flow_action":"data_exchange"})
    );
    assert_eq!(
        requests[2].data()["template"]["components"][0]["parameters"],
        json!([{"type":"action","action":{"flow_token":"opaque"}}])
    );
}

#[laravel::test(app = app)]
async fn invalid_product_and_flow_messages_fail_before_io() {
    use whatsapp_for_laravel_rust::{CatalogId, ProductRetailerId, ProductSection};
    let http = client::fake().prevent_stray_requests();
    let client = whatsapp().await.unwrap();
    let mut section = ProductSection::new("Plants");
    for i in 0..31 {
        section = section.product(ProductRetailerId::new(format!("sku-{i}")).unwrap());
    }
    let products = Message::products(CatalogId::new("1234").unwrap()).body("Pick");
    let flow = Message::flow_named("feedback").body("Survey");
    let invalid: Vec<Message> = vec![
        products.clone().section(section.clone()).into(),
        products.clone().header("Shop").section(section).into(),
        products
            .header("Shop")
            .section(ProductSection::new("Empty"))
            .into(),
        Message::catalog("a".repeat(1025)).into(),
        flow.clone().into(),
        flow.clone()
            .cta("Go")
            .navigate_with("START", json!({}))
            .into(),
        flow.cta("Go").token(" ").into(),
    ];
    for message in invalid {
        assert!(matches!(
            client.to(RECIPIENT).send(message).await,
            Err(Error::InvalidMessage(_))
        ));
    }
    http.assert_sent_count(0);
}
