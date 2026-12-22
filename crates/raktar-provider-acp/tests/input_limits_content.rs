mod support;

use agent_client_protocol::v1::schema::{
    Content, ContentBlock, ContentChunk, EmbeddedResource, EmbeddedResourceResource, ImageContent,
    ResourceLink, SessionUpdate, StopReason, TextResourceContents, ToolCall, ToolCallContent,
    ToolCallStatus, ToolKind,
};
use raktar_provider_acp::{
    AcpConnection, AcpOptions, ActivityBody, ActivityItemChange, ActivityKind,
    MAX_MEDIA_TYPE_CODE_UNITS, MAX_MESSAGE_CHUNK_CODE_UNITS, TurnEvent, TurnRequest, WorkStyle,
};

use support::scripted::ScriptOptions;
use support::turn::{TurnScript, run_turn_scenario};

const TITLE_OR_NAME_LIMIT: usize = 512;
const LINK_DESCRIPTION_LIMIT: usize = 2_048;
const ADDRESS_LIMIT: usize = 4_096;

fn normal() -> TurnRequest {
    TurnRequest {
        message: "Hello".to_owned(),
        model: "model".to_owned(),
        permission_mode: raktar_provider_acp::PermissionMode::Unrestricted,
        work_style: WorkStyle::Normal,
    }
}

fn updates_script(updates: Vec<SessionUpdate>) -> ScriptOptions {
    ScriptOptions {
        turn: TurnScript::Updates {
            updates,
            stop_reason: StopReason::EndTurn,
        },
        ..ScriptOptions::default()
    }
}

async fn collect_events(connection: &mut AcpConnection) -> Vec<TurnEvent> {
    support::timeout::with_timeout(async {
        let mut events = Vec::new();
        loop {
            let event = connection.next_turn_event().await.expect("turn event");
            let is_end = matches!(event, TurnEvent::End(_));
            events.push(event);
            if is_end {
                return events;
            }
        }
    })
    .await
}

fn run_updates(updates: Vec<SessionUpdate>) -> Vec<TurnEvent> {
    let script = updates_script(updates);
    let (events, _log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        connection.start_turn(normal()).await.expect("start turn");
        collect_events(connection).await
    });
    events
}

fn activities(events: &[TurnEvent]) -> Vec<&ActivityItemChange> {
    events
        .iter()
        .filter_map(|event| match event {
            TurnEvent::Activity(change) => Some(change),
            _ => None,
        })
        .collect()
}

fn changes_of(events: &[TurnEvent], kind: ActivityKind) -> Vec<&ActivityItemChange> {
    activities(events)
        .into_iter()
        .filter(|change| change.kind == kind)
        .collect()
}

fn text_of(change: &ActivityItemChange) -> &str {
    match &change.body {
        ActivityBody::Text { text } => text,
        other => panic!("expected text body, got {other:?}"),
    }
}

fn tool_output_of(change: &ActivityItemChange) -> Option<&str> {
    match &change.body {
        ActivityBody::Tool { output, .. } => output.as_deref(),
        other => panic!("expected tool body, got {other:?}"),
    }
}

fn message_text_of_block(block: ContentBlock) -> String {
    let events = run_updates(vec![SessionUpdate::AgentMessageChunk(ContentChunk::new(
        block,
    ))]);
    let changes = changes_of(&events, ActivityKind::Message);
    let last = changes.last().expect("message change");
    text_of(last).to_owned()
}

fn tool_output_of_content(content: Vec<ToolCallContent>) -> Option<String> {
    let events = run_updates(vec![SessionUpdate::ToolCall(
        ToolCall::new("tool-1", "Tool")
            .kind(ToolKind::Read)
            .status(ToolCallStatus::Completed)
            .content(content),
    )]);
    let changes = changes_of(&events, ActivityKind::FileRead);
    tool_output_of(changes.last().expect("tool change")).map(str::to_owned)
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

#[test]
// Spec 05 B153, B160. Input limits row: Content block that is not plain text.
fn b160_image_block_shows_kind_and_media_type() {
    let block = ContentBlock::Image(ImageContent::new("AAAA", " image/png "));
    assert_eq!(message_text_of_block(block), "image: image/png");
}

#[test]
// Spec 05 B152, B153, B160, B155. Input limits row: Content block that is not plain text.
fn b160_image_fields_trim_cut_and_drop_data_address() {
    let long_mime = format!(" {} ", "m".repeat(MAX_MEDIA_TYPE_CODE_UNITS + 1));
    let long_uri = format!(" {} ", "u".repeat(ADDRESS_LIMIT + 1));
    let image = ImageContent::new("AAAA", long_mime).uri(long_uri);
    let expected = format!(
        "image: {}, {}",
        "m".repeat(MAX_MEDIA_TYPE_CODE_UNITS),
        "u".repeat(ADDRESS_LIMIT)
    );
    assert_eq!(message_text_of_block(ContentBlock::Image(image)), expected);

    let data_image = ImageContent::new("AAAA", "image/png").uri("data:image/png;base64,AAAA");
    assert_eq!(
        message_text_of_block(ContentBlock::Image(data_image)),
        "image: image/png"
    );
}

#[test]
// Spec 05 B152, B153, B155, B160. Input limits row: Content block that is not plain text.
fn b160_resource_text_shows_text_and_keeps_start_bound() {
    let short = TextResourceContents::new("  hello  ", "file:///a");
    let block = ContentBlock::Resource(EmbeddedResource::new(
        EmbeddedResourceResource::TextResourceContents(short),
    ));
    assert_eq!(message_text_of_block(block), "  hello  ");

    let at_bound = "r".repeat(MAX_MESSAGE_CHUNK_CODE_UNITS);
    let rc = TextResourceContents::new(at_bound.clone(), "file:///a");
    let block = ContentBlock::Resource(EmbeddedResource::new(
        EmbeddedResourceResource::TextResourceContents(rc),
    ));
    assert_eq!(message_text_of_block(block), at_bound);

    let over = "r".repeat(MAX_MESSAGE_CHUNK_CODE_UNITS + 1);
    let rc = TextResourceContents::new(over, "file:///a");
    let block = ContentBlock::Resource(EmbeddedResource::new(
        EmbeddedResourceResource::TextResourceContents(rc),
    ));
    let cut = message_text_of_block(block);
    assert_eq!(utf16_len(&cut), MAX_MESSAGE_CHUNK_CODE_UNITS);
    assert_eq!(cut, "r".repeat(MAX_MESSAGE_CHUNK_CODE_UNITS));
}

#[test]
// Spec 05 B152, B153, B155, B160. Input limits row: Content block that is not plain text.
fn b160_resource_link_shows_title_or_name_description_and_address() {
    let link = ResourceLink::new("fallback", "https://example/a")
        .title("  My Title  ")
        .description("  Details  ");
    assert_eq!(
        message_text_of_block(ContentBlock::ResourceLink(link)),
        "My Title\nDetails\nhttps://example/a"
    );

    let link = ResourceLink::new(" fallback ", "data:text/plain,hi").title("   ");
    assert_eq!(
        message_text_of_block(ContentBlock::ResourceLink(link)),
        "fallback"
    );

    let long_title = "T".repeat(TITLE_OR_NAME_LIMIT + 1);
    let long_description = "D".repeat(LINK_DESCRIPTION_LIMIT + 1);
    let long_address = format!("https://example/{}", "a".repeat(ADDRESS_LIMIT));
    let link = ResourceLink::new("fallback", long_address)
        .title(long_title)
        .description(long_description);
    let expected = format!(
        "{}\n{}\n{}",
        "T".repeat(TITLE_OR_NAME_LIMIT),
        "D".repeat(LINK_DESCRIPTION_LIMIT),
        format!("https://example/{}", "a".repeat(ADDRESS_LIMIT))
            .chars()
            .take(ADDRESS_LIMIT)
            .collect::<String>()
    );
    assert_eq!(
        message_text_of_block(ContentBlock::ResourceLink(link)),
        expected
    );
}

#[test]
// Spec 05 B152, B153, B155, B160. Input limits row: Content block that is not plain text.
fn b160_content_block_fields_at_bound_stay_whole() {
    let media_type = "m".repeat(MAX_MEDIA_TYPE_CODE_UNITS);
    let address = "u".repeat(ADDRESS_LIMIT);
    let image = ImageContent::new("AAAA", media_type.clone()).uri(address.clone());
    let expected_image = format!("image: {media_type}, {address}");
    assert_eq!(
        message_text_of_block(ContentBlock::Image(image)),
        expected_image
    );

    let title = "T".repeat(TITLE_OR_NAME_LIMIT);
    let name = "N".repeat(TITLE_OR_NAME_LIMIT);
    let description = "D".repeat(LINK_DESCRIPTION_LIMIT);
    let link = ResourceLink::new(name.clone(), address.clone())
        .title(title.clone())
        .description(description.clone());
    let expected_link = format!("{title}\n{description}\n{address}");
    assert_eq!(
        message_text_of_block(ContentBlock::ResourceLink(link)),
        expected_link
    );

    let fallback_link = ResourceLink::new(name.clone(), "file:///x");
    assert_eq!(
        message_text_of_block(ContentBlock::ResourceLink(fallback_link)),
        format!("{name}\nfile:///x")
    );
}

#[test]
// Spec 05 B153, B160. Input limits row: Content block that is not plain text.
fn b160_tool_call_non_text_content_shows_as_text_and_cuts_title() {
    let image = ContentBlock::Image(ImageContent::new("AAAA", "image/png"));
    let long_title = "L".repeat(TITLE_OR_NAME_LIMIT + 1);
    let link = ContentBlock::ResourceLink(ResourceLink::new("name", "file:///x").title(long_title));
    let output = tool_output_of_content(vec![
        ToolCallContent::Content(Content::new(image)),
        ToolCallContent::Content(Content::new(link)),
    ])
    .expect("tool output");
    let expected = format!(
        "image: image/png\n{}\nfile:///x",
        "L".repeat(TITLE_OR_NAME_LIMIT)
    );
    assert_eq!(output, expected);
}
