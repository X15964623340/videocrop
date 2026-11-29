//! 裁剪区域模型。
//!
//! 核心思路：界面上框选出来的区域用**归一化坐标**（0.0 ~ 1.0）保存，
//! 这样同一个裁剪框可以直接套用到分辨率不同的整批视频上；
//! 真正喂给 ffmpeg 之前再按每支视频的实际尺寸换算成像素，
//! 并对齐到偶数（H.264/H.265 的 4:2:0 色度采样要求宽高为偶数）。

use serde::{Deserialize, Serialize};

/// 归一化裁剪框，坐标相对于整帧，单位为 1.0。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct NormRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Default for NormRect {
    fn default() -> Self {
        Self::full()
    }
}

impl NormRect {
    pub fn full() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
        }
    }

    /// 是否就是整帧（没有裁剪意义）。
    pub fn is_full(&self) -> bool {
        self.x.abs() < 1e-4
            && self.y.abs() < 1e-4
            && (self.w - 1.0).abs() < 1e-4
            && (self.h - 1.0).abs() < 1e-4
    }

    /// 用两点的最小/最大构造，自动纠正反向拖拽。
    pub fn from_corners(x0: f32, y0: f32, x1: f32, y1: f32) -> Self {
        let (x, w) = if x0 <= x1 { (x0, x1 - x0) } else { (x1, x0 - x1) };
        let (y, h) = if y0 <= y1 { (y0, y1 - y0) } else { (y1, y0 - y1) };
        let mut r = Self { x, y, w, h };
        r.normalize();
        r
    }

    /// 夹到 [0,1] 并且保证宽高不为 0。
    pub fn normalize(&mut self) {
        let x = self.x.clamp(0.0, 1.0);
        let y = self.y.clamp(0.0, 1.0);
        let w = self.w.clamp(0.0, 1.0 - x).max(0.004);
        let h = self.h.clamp(0.0, 1.0 - y).max(0.004);
        self.x = x;
        self.y = y;
        self.w = w.min(1.0 - x);
        self.h = h.min(1.0 - y);
    }

    /// 按目标画幅比例（宽/高）取最大的居中区域。
    pub fn centered_with_aspect(aspect: f32, vw: u32, vh: u32) -> Self {
        let vw = vw.max(2);
        let vh = vh.max(2);
        let frame = vw as f32 / vh as f32;
        let (mut w_px, mut h_px) = if aspect >= frame {
            (vw as f32, vw as f32 / aspect)
        } else {
            (vh as f32 * aspect, vh as f32)
        };
        w_px = w_px.round();
        h_px = h_px.round();
        let w = even_size(w_px as u32).min(vw);
        let h = even_size(h_px as u32).min(vh);
        let x = even_floor(vw.saturating_sub(w) / 2);
        let y = even_floor(vh.saturating_sub(h) / 2);
        Self::from_px(PxRect { x, y, w, h }, vw, vh)
    }

    /// 归一化坐标 -> 实际像素（宽高对齐偶数，位置在合法范围内）。
    pub fn to_px(&self, vw: u32, vh: u32) -> PxRect {
        let vw = vw.max(2);
        let vh = vh.max(2);
        let w = even_size(((self.w.clamp(0.0, 1.0) * vw as f32).round() as u32).clamp(2, vw)).min(vw);
        let h = even_size(((self.h.clamp(0.0, 1.0) * vh as f32).round() as u32).clamp(2, vh)).min(vh);
        let x = even_floor((self.x.clamp(0.0, 1.0) * vw as f32).round() as u32);
        let y = even_floor((self.y.clamp(0.0, 1.0) * vh as f32).round() as u32);
        PxRect {
            x: x.min(vw - w),
            y: y.min(vh - h),
            w,
            h,
        }
    }

    /// 像素 -> 归一化。
    pub fn from_px(p: PxRect, vw: u32, vh: u32) -> Self {
        let vw = vw.max(1) as f32;
        let vh = vh.max(1) as f32;
        let mut r = Self {
            x: p.x as f32 / vw,
            y: p.y as f32 / vh,
            w: p.w as f32 / vw,
            h: p.h as f32 / vh,
        };
        r.normalize();
        r
    }
}

/// 实际像素裁剪框。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PxRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl PxRect {
    pub fn is_full(&self, vw: u32, vh: u32) -> bool {
        self.x == 0 && self.y == 0 && self.w == vw && self.h == vh
    }

    /// ffmpeg 滤镜串：crop=w:h:x:y
    pub fn filter(&self) -> String {
        format!("crop={}:{}:{}:{}", self.w, self.h, self.x, self.y)
    }
}

/// 尺寸对齐偶数，且至少为 2（H.264 的 4:2:0 要求宽高偶数）。
fn even_size(v: u32) -> u32 {
    (v & !1).max(2)
}

/// 起点对齐偶数：起点必须是偶数，否则色度平面会错位。
/// 注意不能在这里兜底成 2，否则会把贴着边界的框挤变形。
fn even_floor(v: u32) -> u32 {
    v & !1
}

/// 常用画幅比例预设。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AspectPreset {
    Free,
    R1x1,
    R9x16,
    R16x9,
    R4x5,
    R3x4,
    R21x9,
}

impl AspectPreset {
    pub const ALL: [AspectPreset; 7] = [
        AspectPreset::Free,
        AspectPreset::R1x1,
        AspectPreset::R9x16,
        AspectPreset::R16x9,
        AspectPreset::R4x5,
        AspectPreset::R3x4,
        AspectPreset::R21x9,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            AspectPreset::Free => "自由",
            AspectPreset::R1x1 => "1:1",
            AspectPreset::R9x16 => "9:16",
            AspectPreset::R16x9 => "16:9",
            AspectPreset::R4x5 => "4:5",
            AspectPreset::R3x4 => "3:4",
            AspectPreset::R21x9 => "21:9",
        }
    }

    /// None 表示不锁定比例。
    pub fn ratio(&self) -> Option<f32> {
        match self {
            AspectPreset::Free => None,
            AspectPreset::R1x1 => Some(1.0),
            AspectPreset::R9x16 => Some(9.0 / 16.0),
            AspectPreset::R16x9 => Some(16.0 / 9.0),
            AspectPreset::R4x5 => Some(4.0 / 5.0),
            AspectPreset::R3x4 => Some(3.0 / 4.0),
            AspectPreset::R21x9 => Some(21.0 / 9.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_frame_maps_to_full_pixels() {
        let px = NormRect::full().to_px(1920, 1080);
        assert_eq!(px, PxRect { x: 0, y: 0, w: 1920, h: 1080 });
        assert!(px.is_full(1920, 1080));
    }

    #[test]
    fn odd_pixels_are_snapped_to_even() {
        let px = NormRect { x: 0.0, y: 0.0, w: 0.5, h: 0.5 }.to_px(1921, 1081);
        assert_eq!(px.w % 2, 0);
        assert_eq!(px.h % 2, 0);
        assert_eq!(px.x % 2, 0);
        assert_eq!(px.y % 2, 0);
    }

    #[test]
    fn rect_never_exceeds_frame() {
        let r = NormRect { x: 0.9, y: 0.9, w: 0.8, h: 0.8 };
        let px = r.to_px(1280, 720);
        assert!(px.x + px.w <= 1280);
        assert!(px.y + px.h <= 720);
    }

    #[test]
    fn centered_nine_sixteen_is_exact() {
        let r = NormRect::centered_with_aspect(9.0 / 16.0, 1920, 1080);
        let px = r.to_px(1920, 1080);
        assert_eq!(px.h, 1080);
        assert_eq!(px.w, 608); // 1080 * 9/16 = 607.5 -> 608 (偶数)
        assert_eq!(px.x, 656);
        assert_eq!(px.y, 0);
    }

    #[test]
    fn corners_handle_reverse_drag() {
        let r = NormRect::from_corners(0.6, 0.7, 0.2, 0.3);
        assert!((r.x - 0.2).abs() < 1e-5);
        assert!((r.y - 0.3).abs() < 1e-5);
        assert!((r.w - 0.4).abs() < 1e-5);
        assert!((r.h - 0.4).abs() < 1e-5);
    }

    #[test]
    fn roundtrip_px_norm() {
        let px = PxRect { x: 320, y: 180, w: 960, h: 720 };
        let r = NormRect::from_px(px, 1920, 1080);
        assert_eq!(r.to_px(1920, 1080), px);
    }
}

