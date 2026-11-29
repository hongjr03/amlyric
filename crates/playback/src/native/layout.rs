//! Layout of the client's player object graph, derived from what the client
//! ships instead of pinned per version.
//!
//! The interface vtable comes from MSVC RTTI in `AMP.Services.dll`; the vtable
//! slot of every property comes from the method order in `AMP.Services.winmd`;
//! the field offset comes from decoding that property's getter. A derivation
//! that does not produce a consistent object graph is reported as a failure
//! instead of being guessed at.
use super::{image::Image, metadata::Metadata};

/// Vtable RVAs and implementation field offsets, relative to the module base.
#[derive(Clone, Copy)]
pub(super) struct Layout {
    pub factory: u32,
    pub player: u32,
    pub item: u32,
    pub state: u32,
    pub descriptor: u32,
    pub lyrics: u32,
    pub artwork: u32,
    pub factory_current: usize,
    pub player_item: usize,
    pub player_state: usize,
    pub item_artwork: usize,
    pub item_title: usize,
    pub item_artist: Option<usize>,
    pub item_album: Option<usize>,
    pub item_subtitle: Option<usize>,
    pub item_position: usize,
    pub item_duration: usize,
    pub item_queue: usize,
    pub item_lyrics: usize,
    pub state_flags: usize,
    pub descriptor_adam_id: usize,
    /// Distance between the item's own and its container's descriptor fields.
    pub descriptor_delta: usize,
    pub lyrics_state: usize,
    pub lyrics_source: usize,
    pub lyrics_ttml: usize,
    pub artwork_uri: usize,
}

/// Largest field offset accepted; the observed objects stay below 0x200.
const FIELD_LIMIT: usize = 0x800;

impl Layout {
    pub fn derive(services: &[u8], metadata: &[u8]) -> Result<Self, String> {
        let image = Image::parse(services)
            .ok_or_else(|| "AMP.Services.dll is not a PE image".to_string())?;
        let meta = Metadata::parse(metadata)
            .ok_or_else(|| "AMP.Services.winmd has no metadata root".to_string())?;
        // One RTTI sweep; every lookup below is a name match over its result.
        let tables = image.vtables();

        let vtable = |interface: &str| {
            Image::lookup(&tables, None, interface)
                .ok_or_else(|| format!("{interface}: no unique vtable in RTTI"))
        };
        let field = |interface: &str, property: &str| -> Result<usize, String> {
            let table = Image::lookup(&tables, None, interface)
                .ok_or_else(|| format!("{interface}: no unique vtable in RTTI"))?;
            let slot = meta
                .method_index(interface, property)
                .ok_or_else(|| format!("{interface}.{property}: missing from metadata"))?;
            let getter = image
                .slot(table, 6 + slot)
                .ok_or_else(|| format!("{interface}.{property}: getter outside the image"))?;
            let offset = image
                .field_offset(getter)
                .ok_or_else(|| format!("{interface}.{property}: no field displacement"))?;
            if offset == 0 || offset >= FIELD_LIMIT {
                return Err(format!(
                    "{interface}.{property}: implausible offset {offset:#x}"
                ));
            }
            Ok(offset)
        };

        let factory = vtable("IPlayerStatics")?;
        let player = vtable("IPlayer")?;
        let item = vtable("INowPlayingItem")?;
        let state = vtable("IPlayerState")?;
        let descriptor = vtable("IContentDescriptor")?;
        let lyrics = vtable("ILyricsInfo")?;
        let artwork = vtable("IArtwork")?;

        let factory_current = field("IPlayerStatics", "get_Current")?;
        let player_item = field("IPlayer", "get_NowPlayingItem")?;
        let player_state = field("IPlayer", "get_PlayerState")?;
        let item_artwork = field("INowPlayingItem", "get_Artwork")?;
        let item_title = field("INowPlayingItem", "get_Name")?;
        let item_artist = field("INowPlayingItem", "get_Artist").ok();
        let item_album = field("INowPlayingItem", "get_Album").ok();
        let item_subtitle = field("INowPlayingItem", "get_Subtitle").ok();
        let item_position = field("INowPlayingItem", "get_CurrentPosition")?;
        let item_duration = field("INowPlayingItem", "get_Duration")?;
        let item_queue = field("INowPlayingItem", "get_PlayQueueItemID")?;
        let item_lyrics = field("INowPlayingItem", "get_LyricsInfo")?;
        let state_flags = field("IPlayerState", "get_CanPlay")?;
        let can_pause = field("IPlayerState", "get_CanPause")?;
        let descriptor_adam_id = field("IContentDescriptor", "get_AdamId")?;
        // The item implements `IContentDescriptorDriven` from a subobject, so
        // these displacements are relative to that subobject. Their difference
        // identifies which live pointer is the item's own descriptor.
        let driven = Image::lookup(&tables, Some("NowPlayingItem"), "IContentDescriptorDriven")
            .ok_or_else(|| "NowPlayingItem: no IContentDescriptorDriven vtable".to_string())?;
        let driven_field = |property: &str| -> Result<usize, String> {
            let slot = meta
                .method_index("IContentDescriptorDriven", property)
                .ok_or_else(|| format!("IContentDescriptorDriven.{property}: missing"))?;
            let getter = image
                .slot(driven, 6 + slot)
                .ok_or_else(|| format!("IContentDescriptorDriven.{property}: getter"))?;
            image
                .field_offset(getter)
                .ok_or_else(|| format!("IContentDescriptorDriven.{property}: no displacement"))
        };
        let own = driven_field("get_ContentDescriptor")?;
        let container = driven_field("get_ContainerContentDescriptor")?;
        let descriptor_delta = container
            .checked_sub(own)
            .filter(|delta| *delta != 0)
            .ok_or_else(|| "IContentDescriptorDriven: descriptor fields not ordered".to_string())?;
        let lyrics_state = field("ILyricsInfo", "get_LyricsState")?;
        let lyrics_source = field("ILyricsInfo", "get_LyricsSource")?;
        let artwork_uri = field("IArtwork", "get_Uri")?;

        // `GetTTML` forwards through a shared copier that only returns a string
        // when the state field equals three; both displacements are decoded.
        let ttml_slot = meta
            .method_index("ILyricsInfo", "GetTTML")
            .ok_or_else(|| "ILyricsInfo.GetTTML: missing from metadata".to_string())?;
        let ttml_getter = image
            .slot(lyrics, 6 + ttml_slot)
            .ok_or_else(|| "ILyricsInfo.GetTTML: getter outside the image".to_string())?;
        let (gated_state, lyrics_ttml) = image
            .state_gated_field(ttml_getter)
            .ok_or_else(|| "ILyricsInfo.GetTTML: no state-gated string".to_string())?;

        // Independent cross-checks: the decoded displacements must describe the
        // same object the getters do.
        if can_pause != state_flags + 1 {
            return Err(format!(
                "IPlayerState: flags at {state_flags:#x}/{can_pause:#x} are not adjacent"
            ));
        }
        if lyrics_source != lyrics_state + 4 {
            return Err(format!(
                "ILyricsInfo: state/source at {lyrics_state:#x}/{lyrics_source:#x} are not adjacent"
            ));
        }
        if gated_state != lyrics_state || lyrics_ttml <= lyrics_source {
            return Err(format!(
                "ILyricsInfo.GetTTML: gated state {gated_state:#x}, string {lyrics_ttml:#x} disagree"
            ));
        }
        for (name, offset) in [
            ("position", item_position),
            ("duration", item_duration),
            ("queue", item_queue),
            ("lyrics", item_lyrics),
            ("adam_id", descriptor_adam_id),
        ] {
            if offset >= FIELD_LIMIT {
                return Err(format!("{name}: implausible offset {offset:#x}"));
            }
        }
        let tables = [factory, player, item, state, descriptor, lyrics, artwork];
        for (index, left) in tables.iter().enumerate() {
            if tables[index + 1..].contains(left) {
                return Err("two interfaces share one vtable".to_string());
            }
        }

        Ok(Self {
            factory,
            player,
            item,
            state,
            descriptor,
            lyrics,
            artwork,
            factory_current,
            player_item,
            player_state,
            item_artwork,
            item_title,
            item_artist,
            item_album,
            item_subtitle,
            item_position,
            item_duration,
            item_queue,
            item_lyrics,
            state_flags,
            descriptor_adam_id,
            descriptor_delta,
            lyrics_state,
            lyrics_source,
            lyrics_ttml,
            artwork_uri,
        })
    }
}

impl std::fmt::Display for Layout {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            out,
            "vtables factory={:#x} player={:#x} item={:#x} state={:#x} descriptor={:#x} lyrics={:#x} artwork={:#x}\n\
             fields current={:#x} item={:#x} state={:#x} title={:#x} artist={:?} album={:?} subtitle={:?} position={:#x} duration={:#x} queue={:#x} lyrics={:#x} artwork={:#x} adam_id={:#x} descriptor_delta={:#x} flags={:#x} lyric_state={:#x} lyric_source={:#x} lyric_ttml={:#x} uri={:#x}",
            self.factory,
            self.player,
            self.item,
            self.state,
            self.descriptor,
            self.lyrics,
            self.artwork,
            self.factory_current,
            self.player_item,
            self.player_state,
            self.item_title,
            self.item_artist,
            self.item_album,
            self.item_subtitle,
            self.item_position,
            self.item_duration,
            self.item_queue,
            self.item_lyrics,
            self.item_artwork,
            self.descriptor_adam_id,
            self.descriptor_delta,
            self.state_flags,
            self.lyrics_state,
            self.lyrics_source,
            self.lyrics_ttml,
            self.artwork_uri,
        )
    }
}
