//! Шум: настройки FastNoise Lite из данных (`noise:` в прототипах) и генератор. Образец —
//! `Robust.Shared/Noise/FastNoiseLite.cs` (FastNoise Lite 1.0.1, MIT, Jordan Peck) Robust
//! @ 1afd692; генератор — крейт `fastnoise-lite` того же автора (ADR-0022).
//!
//! Как в Robust: поля из данных присваиваются без сеттеров, поэтому тип шума не пересчитывает
//! 3D-преобразование (`DefaultOpenSimplex2`), а фрактальная граница считается после чтения.

use fastnoise_lite::FastNoiseLite;
use serde::{Deserialize, Serialize};

pub use fastnoise_lite::{
    CellularDistanceFunction, CellularReturnType, DomainWarpType, FractalType, NoiseType,
    RotationType3D,
};

/// Тип шума в данных (`NoiseType`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoiseKind {
    #[default]
    OpenSimplex2,
    OpenSimplex2S,
    Cellular,
    Perlin,
    ValueCubic,
    Value,
}

/// Фрактал в данных (`FractalType`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FractalKind {
    #[default]
    None,
    FBm,
    Ridged,
    PingPong,
    DomainWarpProgressive,
    DomainWarpIndependent,
}

/// Поворот 3D в данных (`RotationType3D`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Rotation3DKind {
    #[default]
    None,
    ImproveXYPlanes,
    ImproveXZPlanes,
}

/// Клеточное расстояние в данных (`CellularDistanceFunction`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CellularDistanceKind {
    Euclidean,
    #[default]
    EuclideanSq,
    Manhattan,
    Hybrid,
}

/// Клеточный результат в данных (`CellularReturnType`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CellularReturnKind {
    CellValue,
    #[default]
    Distance,
    Distance2,
    Distance2Add,
    Distance2Sub,
    Distance2Mul,
    Distance2Div,
}

/// Искажение пространства в данных (`DomainWarpType`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DomainWarpKind {
    #[default]
    OpenSimplex2,
    OpenSimplex2Reduced,
    BasicGrid,
}

fn seed() -> i32 {
    1337
}
fn frequency() -> f32 {
    0.01
}
fn octaves() -> i32 {
    3
}
fn two() -> f32 {
    2.0
}
fn half() -> f32 {
    0.5
}
fn one() -> f32 {
    1.0
}

/// Настройки шума (`FastNoiseLite` как `DataDefinition`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoiseSettings {
    #[serde(default = "seed")]
    pub seed: i32,
    #[serde(default = "frequency")]
    pub frequency: f32,
    #[serde(default)]
    pub noise_type: NoiseKind,
    #[serde(default, rename = "rotationType3D")]
    pub rotation_type_3d: Rotation3DKind,
    #[serde(default)]
    pub fractal_type: FractalKind,
    #[serde(default = "octaves")]
    pub octaves: i32,
    #[serde(default = "two")]
    pub lacunarity: f32,
    #[serde(default = "half")]
    pub gain: f32,
    #[serde(default)]
    pub weighted_strength: f32,
    #[serde(default = "two")]
    pub ping_pong_strength: f32,
    #[serde(default)]
    pub cellular_distance_function: CellularDistanceKind,
    #[serde(default)]
    pub cellular_return_type: CellularReturnKind,
    #[serde(default = "one")]
    pub cellular_jitter_modifier: f32,
    #[serde(default)]
    pub domain_warp_type: DomainWarpKind,
    #[serde(default = "one")]
    pub domain_warp_amp: f32,
}

impl Default for NoiseSettings {
    /// `new FastNoiseLite()`: зерно 1337.
    fn default() -> Self {
        Self::with_seed(1337)
    }
}

impl NoiseSettings {
    /// `new FastNoiseLite(seed)`.
    pub fn with_seed(seed: i32) -> Self {
        Self {
            seed,
            frequency: frequency(),
            noise_type: NoiseKind::default(),
            rotation_type_3d: Rotation3DKind::default(),
            fractal_type: FractalKind::default(),
            octaves: octaves(),
            lacunarity: two(),
            gain: half(),
            weighted_strength: 0.0,
            ping_pong_strength: two(),
            cellular_distance_function: CellularDistanceKind::default(),
            cellular_return_type: CellularReturnKind::default(),
            cellular_jitter_modifier: one(),
            domain_warp_type: DomainWarpKind::default(),
            domain_warp_amp: one(),
        }
    }

    /// Копия с зерном, сдвинутым на `offset` по кругу (`GetSeed() + seed`).
    pub fn offset_seed(&self, offset: i32) -> Self {
        Self {
            seed: self.seed.wrapping_add(offset),
            ..self.clone()
        }
    }

    /// Генератор с этими настройками.
    pub fn build(&self) -> Noise {
        let mut noise = FastNoiseLite::with_seed(self.seed);
        noise.frequency = self.frequency;
        // Полями, а не сеттерами: 3D-преобразование остаётся по умолчанию, как в Robust.
        noise.noise_type = match self.noise_type {
            NoiseKind::OpenSimplex2 => NoiseType::OpenSimplex2,
            NoiseKind::OpenSimplex2S => NoiseType::OpenSimplex2S,
            NoiseKind::Cellular => NoiseType::Cellular,
            NoiseKind::Perlin => NoiseType::Perlin,
            NoiseKind::ValueCubic => NoiseType::ValueCubic,
            NoiseKind::Value => NoiseType::Value,
        };
        noise.rotation_type_3d = match self.rotation_type_3d {
            Rotation3DKind::None => RotationType3D::None,
            Rotation3DKind::ImproveXYPlanes => RotationType3D::ImproveXYPlanes,
            Rotation3DKind::ImproveXZPlanes => RotationType3D::ImproveXZPlanes,
        };
        noise.fractal_type = match self.fractal_type {
            FractalKind::None => FractalType::None,
            FractalKind::FBm => FractalType::FBm,
            FractalKind::Ridged => FractalType::Ridged,
            FractalKind::PingPong => FractalType::PingPong,
            FractalKind::DomainWarpProgressive => FractalType::DomainWarpProgressive,
            FractalKind::DomainWarpIndependent => FractalType::DomainWarpIndependent,
        };
        noise.lacunarity = self.lacunarity;
        noise.gain = self.gain;
        noise.weighted_strength = self.weighted_strength;
        noise.ping_pong_strength = self.ping_pong_strength;
        noise.cellular_distance_function = match self.cellular_distance_function {
            CellularDistanceKind::Euclidean => CellularDistanceFunction::Euclidean,
            CellularDistanceKind::EuclideanSq => CellularDistanceFunction::EuclideanSq,
            CellularDistanceKind::Manhattan => CellularDistanceFunction::Manhattan,
            CellularDistanceKind::Hybrid => CellularDistanceFunction::Hybrid,
        };
        noise.cellular_return_type = match self.cellular_return_type {
            CellularReturnKind::CellValue => CellularReturnType::CellValue,
            CellularReturnKind::Distance => CellularReturnType::Distance,
            CellularReturnKind::Distance2 => CellularReturnType::Distance2,
            CellularReturnKind::Distance2Add => CellularReturnType::Distance2Add,
            CellularReturnKind::Distance2Sub => CellularReturnType::Distance2Sub,
            CellularReturnKind::Distance2Mul => CellularReturnType::Distance2Mul,
            CellularReturnKind::Distance2Div => CellularReturnType::Distance2Div,
        };
        noise.cellular_jitter_modifier = self.cellular_jitter_modifier;
        noise.domain_warp_type = match self.domain_warp_type {
            DomainWarpKind::OpenSimplex2 => DomainWarpType::OpenSimplex2,
            DomainWarpKind::OpenSimplex2Reduced => DomainWarpType::OpenSimplex2Reduced,
            DomainWarpKind::BasicGrid => DomainWarpType::BasicGrid,
        };
        noise.domain_warp_amp = self.domain_warp_amp;
        // Граница фрактала — после чтения (`AfterDeserialization`).
        noise.set_fractal_octaves(Some(self.octaves));
        Noise(noise)
    }
}

/// Генератор шума (`FastNoiseLite.GetNoise`): значения в `[-1, 1]`.
pub struct Noise(FastNoiseLite);

impl Noise {
    /// 2D (`GetNoise(x, y)`).
    pub fn get_2d(&self, x: f32, y: f32) -> f32 {
        self.0.get_noise_2d(x, y)
    }

    /// 3D (`GetNoise(x, y, z)`).
    pub fn get_3d(&self, x: f32, y: f32, z: f32) -> f32 {
        self.0.get_noise_3d(x, y, z)
    }
}

impl std::fmt::Debug for Noise {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Noise")
            .field("seed", &self.0.seed)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> NoiseSettings {
        astrocore_data::from_node(&astrocore_data::parse_yaml(text).unwrap()).unwrap()
    }

    #[test]
    fn data_uses_robust_names_and_defaults() {
        let settings = parse(
            "frequency: 0.055\nnoiseType: Cellular\nfractalType: FBm\noctaves: 3\n\
             lacunarity: 2\ncellularDistanceFunction: Euclidean\ncellularReturnType: Distance2\n",
        );
        assert_eq!(settings.seed, 1337);
        assert_eq!(settings.noise_type, NoiseKind::Cellular);
        assert_eq!(
            settings.cellular_distance_function,
            CellularDistanceKind::Euclidean
        );
        assert_eq!(settings.cellular_return_type, CellularReturnKind::Distance2);
        assert_eq!(settings.gain, 0.5);
        assert_eq!(parse("{}"), NoiseSettings::default());
        assert_eq!(NoiseSettings::with_seed(0).seed, 0);
    }

    #[test]
    fn noise_is_bounded_repeatable_and_seeded() {
        let settings = parse("noiseType: OpenSimplex2\nfractalType: FBm\nfrequency: 0.05\n");
        let a = settings.build();
        let b = settings.build();
        let other = settings.offset_seed(1).build();
        let mut differs = false;
        for i in 0..200 {
            let (x, y) = (i as f32 * 1.7, i as f32 * -0.3);
            let value = a.get_2d(x, y);
            assert!((-1.0..=1.0).contains(&value));
            assert_eq!(value, b.get_2d(x, y));
            differs |= value != other.get_2d(x, y);
            assert!((-1.0..=1.0).contains(&a.get_3d(x, y, i as f32)));
        }
        assert!(differs);
        // Сдвиг зерна — по кругу.
        assert_eq!(
            NoiseSettings::with_seed(i32::MAX).offset_seed(1).seed,
            i32::MIN
        );
    }
}
