//! Длина звукового файла на сервере: по заголовку Ogg Vorbis — частота из заголовка
//! опознания и номер последнего сэмпла (позиция последней страницы потока); длины
//! запоминаются. Образец — `AudioSystem.GetAudioLengthImpl` (`Robust.Server/Audio`) и
//! `AudioLoaderOgg.LoadAudioMetadata` (`VorbisReader.TotalTime`) Robust @ 1afd692.
//!
//! Отличие: метаданных из упаковки (`AudioMetadataPrototype`) нет — файл читается всегда;
//! не найденный или нечитаемый файл даёт `None`, а не исключение.
//! Нет пока: файлов WAV (`AudioLoaderWav`).

use std::collections::HashMap;
use std::time::Duration;

use astrocore_resources::Resources;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;

/// Страница Ogg: позиция сэмпла, номер потока и тело.
struct OggPage<'a> {
    granule: i64,
    serial: u32,
    body: &'a [u8],
}

/// Страницы Ogg подряд; на испорченной странице перебор кончается.
fn ogg_pages(mut bytes: &[u8]) -> impl Iterator<Item = OggPage<'_>> {
    std::iter::from_fn(move || {
        if bytes.len() < 27 || &bytes[..4] != b"OggS" {
            return None;
        }
        let granule = i64::from_le_bytes(bytes[6..14].try_into().ok()?);
        let serial = u32::from_le_bytes(bytes[14..18].try_into().ok()?);
        let segments = usize::from(bytes[26]);
        let table = bytes.get(27..27 + segments)?;
        let length: usize = table.iter().map(|&s| usize::from(s)).sum();
        let start = 27 + segments;
        let body = bytes.get(start..start + length)?;
        bytes = &bytes[start + length..];
        Some(OggPage {
            granule,
            serial,
            body,
        })
    })
}

/// Длина Ogg Vorbis (`VorbisReader.TotalTime`): последний сэмпл первого потока на частоту.
pub fn ogg_vorbis_length(bytes: &[u8]) -> Option<Duration> {
    let mut pages = ogg_pages(bytes);
    let first = pages.next()?;
    // Заголовок опознания: тип 1, «vorbis», версия, каналы, частота.
    let header = first.body;
    if header.len() < 16 || header[0] != 1 || &header[1..7] != b"vorbis" {
        return None;
    }
    let rate = u32::from_le_bytes(header[12..16].try_into().ok()?);
    if rate == 0 {
        return None;
    }
    let serial = first.serial;
    let samples = pages
        .filter(|page| page.serial == serial && page.granule >= 0)
        .map(|page| page.granule)
        .last()
        .unwrap_or(0);
    Some(Duration::from_secs_f64(samples as f64 / f64::from(rate)))
}

/// Запомненные длины файлов (`_cachedAudioLengths`).
#[derive(Resource, Debug, Default)]
struct AudioLengths(HashMap<String, Option<Duration>>);

/// Длина звукового файла ресурсов (`GetAudioLength`); путь — как у выбранного звука.
pub fn audio_length(world: &mut World, path: &str) -> Option<Duration> {
    if let Some(known) = world
        .get_resource::<AudioLengths>()
        .and_then(|lengths| lengths.0.get(path).copied())
    {
        return known;
    }
    let length = world
        .get_resource::<Resources>()
        .and_then(|resources| resources.read(path).ok())
        .and_then(|bytes| ogg_vorbis_length(&bytes));
    world
        .get_resource_or_insert_with(AudioLengths::default)
        .0
        .insert(path.to_owned(), length);
    length
}
