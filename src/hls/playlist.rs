use std::fs;

use crate::hls::{detect::detect_m3u8_kind, media::parse_media_playlist, types::M3u8Kind};

#[derive(Debug, thiserror::Error)]
pub enum PlaylistError {
    #[error("Can't open file.")]
    CantOpenFile,
    #[error("The media playlist is invalid.")]
    InvalidMediaPlaylist,
    #[error("Can't detect kind of m3u8 playlist.")]
    CantM3u8KindDetection,
}

#[derive(Debug, Clone)]
pub struct Playlist {
    pub path: String,
    pub total_segments: usize,
    pub total_seconds: f64,
}

impl Playlist {
    pub fn from_path(path: &str) -> Result<Self, PlaylistError> {
        let content = fs::read_to_string(path).map_err(|_| PlaylistError::CantOpenFile)?;

        let kind = detect_m3u8_kind(&content).map_err(|_| PlaylistError::CantM3u8KindDetection)?;
        if kind != M3u8Kind::MediaPlaylist {
            return Err(PlaylistError::InvalidMediaPlaylist);
        }

        let playlist = parse_media_playlist(&content, Some(""));

        Ok(Playlist {
            path: path.to_string(),
            total_segments: playlist.segments.len(),
            total_seconds: playlist
                .segments
                .iter()
                .map(|seg| seg.duration)
                .collect::<Vec<f64>>()
                .iter()
                .sum(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    fn write_temp(content: &str) -> NamedTempFile {
        let mut file = NamedTempFile::new().unwrap();
        file.write_all(content.as_bytes()).unwrap();
        file.flush().unwrap();
        file
    }

    const VALID_MEDIA_PLAYLIST: &str = "\
#EXTM3U
#EXT-X-VERSION:3
#EXT-X-TARGETDURATION:10
#EXT-X-MEDIA-SEQUENCE:0
#EXTINF:10.0,
segment0.ts
#EXTINF:10.0,
segment1.ts
#EXTINF:10.0,
segment2.ts
#EXT-X-ENDLIST
";

    const MASTER_PLAYLIST: &str = "\
#EXTM3U
#EXT-X-STREAM-INF:BANDWIDTH=1280000,RESOLUTION=720x480
low/index.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=2560000,RESOLUTION=1280x720
mid/index.m3u8
";

    #[test]
    fn from_path_valid_media_playlist_returns_playlist() {
        let file = write_temp(VALID_MEDIA_PLAYLIST);
        let path = file.path().to_str().unwrap();

        let result = Playlist::from_path(path);

        assert!(result.is_ok(), "expected Ok, got {:?}", result);
    }

    #[test]
    fn from_path_sets_path_field() {
        let file = write_temp(VALID_MEDIA_PLAYLIST);
        let path = file.path().to_str().unwrap();

        let playlist = Playlist::from_path(path).unwrap();

        assert_eq!(playlist.path, path);
    }

    #[test]
    fn from_path_counts_segments() {
        let file = write_temp(VALID_MEDIA_PLAYLIST);
        let path = file.path().to_str().unwrap();

        let playlist = Playlist::from_path(path).unwrap();

        assert_eq!(playlist.total_segments, 3);
    }

    #[test]
    fn from_path_sums_durations() {
        let file = write_temp(VALID_MEDIA_PLAYLIST);
        let path = file.path().to_str().unwrap();

        let playlist = Playlist::from_path(path).unwrap();

        assert!(
            (playlist.total_seconds - 30.0).abs() < 1e-6,
            "expected 30.0, got {}",
            playlist.total_seconds
        );
    }

    #[test]
    fn from_path_handles_fractional_durations() {
        let content = "\
#EXTM3U
#EXT-X-TARGETDURATION:7
#EXTINF:4.5,
a.ts
#EXTINF:7.25,
b.ts
#EXTINF:2.25,
c.ts
#EXT-X-ENDLIST
";
        let file = write_temp(content);
        let path = file.path().to_str().unwrap();

        let playlist = Playlist::from_path(path).unwrap();

        assert_eq!(playlist.total_segments, 3);
        assert!((playlist.total_seconds - 14.0).abs() < 1e-6);
    }

    #[test]
    fn from_path_empty_media_playlist_has_zero_counts() {
        let content = "\
#EXTM3U
#EXT-X-TARGETDURATION:10
#EXT-X-ENDLIST
";
        let file = write_temp(content);
        let path = file.path().to_str().unwrap();

        let playlist = Playlist::from_path(path).unwrap();

        assert_eq!(playlist.total_segments, 0);
        assert_eq!(playlist.total_seconds, 0.0);
    }

    #[test]
    fn from_path_missing_file_returns_cant_open_file() {
        let result = Playlist::from_path("/definitely/does/not/exist/playlist.m3u8");

        assert!(matches!(result, Err(PlaylistError::CantOpenFile)));
    }

    #[test]
    fn from_path_directory_returns_cant_open_file() {
        // Reading a directory as a string fails on all platforms.
        let result = Playlist::from_path("/");

        assert!(matches!(result, Err(PlaylistError::CantOpenFile)));
    }

    #[test]
    fn from_path_non_utf8_content_returns_cant_open_file() {
        use tempfile::NamedTempFile;
        let mut file = NamedTempFile::new().unwrap();
        // 0xFF is never valid in UTF-8.
        file.write_all(&[0xFF, 0xFE, 0x00]).unwrap();
        file.flush().unwrap();

        let result = Playlist::from_path(file.path().to_str().unwrap());

        assert!(matches!(result, Err(PlaylistError::CantOpenFile)));
    }

    #[test]
    fn from_path_unrecognized_content_returns_kind_detection_error() {
        let file = write_temp("this is not a playlist at all\n");
        let path = file.path().to_str().unwrap();

        let result = Playlist::from_path(path);

        assert!(matches!(result, Err(PlaylistError::CantM3u8KindDetection)));
    }

    #[test]
    fn from_path_empty_file_returns_kind_detection_error() {
        let file = write_temp("");
        let path = file.path().to_str().unwrap();

        let result = Playlist::from_path(path);

        assert!(matches!(result, Err(PlaylistError::CantM3u8KindDetection)));
    }

    #[test]
    fn from_path_master_playlist_returns_invalid_media_playlist() {
        let file = write_temp(MASTER_PLAYLIST);
        let path = file.path().to_str().unwrap();

        let result = Playlist::from_path(path);

        assert!(matches!(result, Err(PlaylistError::InvalidMediaPlaylist)));
    }
}
