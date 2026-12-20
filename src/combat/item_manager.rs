//! Pure-Rust translation of Touhou 07's `ItemManager.cpp` (`some100/th07`).
//!
//! Contains the exact score bonus table, power-level thresholds, drop table,
//! ring-buffer item spawning (with full-power -> cherry conversion), and
//! Point-of-Collection (PoC) auto-collect rules.

use crate::core::rng::Rng;
use crate::game::Difficulty;

/// Maximum simultaneous items (`ItemManager.hpp:64`).
pub const MAX_ITEMS: usize = 1100;

/// Exact `g_FullPowerScoreBonus[31]` table (`ItemManager.cpp:16-19`).
pub const FULL_POWER_SCORE_BONUS: [i32; 31] = [
    10, 20, 30, 40, 50, 60, 70, 80, 90, 100, 200, 300, 400, 500, 600, 700, 800, 900, 1000, 2000,
    3000, 4000, 5000, 6000, 7000, 8000, 9000, 10000, 11000, 12000, 51200,
];

/// Exact `g_PowerLevels[9]` thresholds (`ItemManager.cpp:22`).
pub const POWER_LEVELS: [i32; 9] = [8, 16, 32, 48, 64, 80, 96, 128, 999];

/// Exact `g_ItemDropTable[32]` (`ItemManager.cpp:25-26`).
pub const ITEM_DROP_TABLE: [u8; 32] = [
    0, 0, 1, 0, 1, 0, 0, 7, 1, 1, 0, 0, 7, 1, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 7, 1, 1, 1, 0, 2,
];

/// Item type IDs matching `ItemManager.hpp:7-20`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ManagedItemType {
    PowerSmall = 0,
    Point = 1,
    PowerBig = 2,
    Bomb = 3,
    FullPower = 4,
    Extend = 5,
    PointBullet = 6,
    Cherry = 7,
    CherrySmall = 8,
    Star = 9,
}

impl ManagedItemType {
    /// Converts a numeric ID from `ITEM_DROP_TABLE` or ECL into an item type.
    #[must_use]
    pub const fn from_id(id: u8) -> Self {
        match id {
            0 => Self::PowerSmall,
            1 => Self::Point,
            2 => Self::PowerBig,
            3 => Self::Bomb,
            4 => Self::FullPower,
            5 => Self::Extend,
            6 => Self::PointBullet,
            7 => Self::Cherry,
            8 => Self::CherrySmall,
            _ => Self::Star,
        }
    }
}

/// Movement state matching `ItemState` (`ItemManager.hpp`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ManagedItemState {
    Default,
    AutoCollect,
    MoveRandom,
}

/// Single item slot in [`ItemPool`].
#[derive(Clone, Copy, Debug)]
pub struct ManagedItem {
    pub in_use: bool,
    pub item_type: ManagedItemType,
    pub state: ManagedItemState,
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub target_x: f32,
    pub target_y: f32,
    pub timer: i32,
    pub border_auto_collect: bool,
}

impl ManagedItem {
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            in_use: false,
            item_type: ManagedItemType::Point,
            state: ManagedItemState::Default,
            x: 0.0,
            y: 0.0,
            vx: 0.0,
            vy: 0.0,
            target_x: 0.0,
            target_y: 0.0,
            timer: 0,
            border_auto_collect: false,
        }
    }
}

/// Returns the power tier index (`0..=8`) matching `g_PowerLevels`.
#[must_use]
pub fn power_tier(power: i32) -> usize {
    POWER_LEVELS
        .iter()
        .position(|&threshold| power < threshold)
        .unwrap_or(POWER_LEVELS.len() - 1)
}

/// Returns the full-power score bonus for a given `cherry_combo` index.
#[must_use]
pub fn full_power_bonus(index: usize) -> i32 {
    FULL_POWER_SCORE_BONUS[index.min(FULL_POWER_SCORE_BONUS.len() - 1)]
}

/// Returns whether items should auto-collect toward the player
/// (`ItemManager.cpp:152`).
#[must_use]
pub fn should_poc_autocollect(
    power: i32,
    difficulty: Difficulty,
    player_y: f32,
    poc_y: f32,
    border_active: bool,
) -> bool {
    let high_diff = matches!(difficulty, Difficulty::Extra | Difficulty::Phantasm);
    ((power >= 128 || high_diff) && player_y < poc_y) || border_active
}

/// Exact port of `ITEM_POINT` score calculation (`ItemManager.cpp:251-270`).
#[must_use]
pub fn point_item_score(
    item_y: f32,
    poc_y: f32,
    auto_collect: bool,
    cherry: i32,
    cherry_start: i32,
) -> i32 {
    let mut score = if item_y < poc_y || auto_collect {
        50_000
    } else {
        50_000 - (item_y - poc_y) as i32 * 100
    };
    let effective_cherry = cherry - cherry_start;
    if score >= 50_000 {
        if effective_cherry > 50_000 {
            score = effective_cherry;
        }
    } else if effective_cherry > 50_000 {
        score += (effective_cherry - 50_000) / 5;
    }
    score -= score % 10;
    score.max(0)
}

/// Exact port of `ITEM_CHERRY` max-cherry score calculation (`ItemManager.cpp:424-433`).
#[must_use]
pub fn cherry_item_score(item_y: f32, poc_y: f32, auto_collect: bool) -> i32 {
    let mut score = if item_y < poc_y || auto_collect {
        50_000
    } else {
        50_000 - (item_y - poc_y) as i32 * 100
    };
    score -= score % 10;
    score.max(0)
}

/// Fixed-capacity ring-buffer item pool mirroring `g_ItemManager`.
pub struct ItemPool {
    items: Vec<ManagedItem>,
    next_idx: usize,
    pub active_count: usize,
}

impl Default for ItemPool {
    fn default() -> Self {
        Self::new()
    }
}

impl ItemPool {
    #[must_use]
    pub fn new() -> Self {
        Self {
            items: vec![ManagedItem::empty(); MAX_ITEMS],
            next_idx: 0,
            active_count: 0,
        }
    }

    pub fn clear(&mut self) {
        for item in &mut self.items {
            item.in_use = false;
        }
        self.next_idx = 0;
        self.active_count = 0;
    }

    /// Mirrors `ItemManager::SpawnItem` (`ItemManager.cpp:33-100`).
    /// Converts `PowerSmall` / `PowerBig` to `Cherry` when `power >= 128`.
    pub fn spawn(
        &mut self,
        x: f32,
        y: f32,
        mut item_type: ManagedItemType,
        state: ManagedItemState,
        power: i32,
        rng: &mut Rng,
    ) -> Option<usize> {
        if power >= 128
            && matches!(
                item_type,
                ManagedItemType::PowerSmall | ManagedItemType::PowerBig
            )
        {
            item_type = ManagedItemType::Cherry;
        }
        let len = self.items.len();
        for _ in 0..len {
            let idx = self.next_idx;
            self.next_idx = (self.next_idx + 1) % len;
            let slot = &mut self.items[idx];
            if slot.in_use {
                continue;
            }
            slot.in_use = true;
            slot.x = x;
            slot.y = y;
            slot.vx = 0.0;
            slot.vy = -2.2;
            slot.item_type = item_type;
            slot.state = state;
            slot.timer = 0;
            slot.border_auto_collect = false;
            if state == ManagedItemState::MoveRandom {
                slot.target_x = rng.get_random_f32_in_range(288.0) + 48.0;
                slot.target_y = rng.get_random_f32_in_range(192.0) - 64.0;
                slot.vx = x;
                slot.vy = y;
            }
            return Some(idx);
        }
        None
    }

    /// Updates all active items for one frame (`ItemManager.cpp:105-180`).
    pub fn update(
        &mut self,
        player_x: f32,
        player_y: f32,
        player_spawning: bool,
        collect_speed: f32,
        poc_active: bool,
        border_active: bool,
    ) {
        self.active_count = 0;
        for item in &mut self.items {
            if !item.in_use {
                continue;
            }
            self.active_count += 1;
            if item.state == ManagedItemState::MoveRandom {
                if item.timer < 60 {
                    let t = item.timer as f32 / 60.0;
                    item.x = item.target_x * t + item.vx * (1.0 - t);
                    item.y = item.target_y * t + item.vy * (1.0 - t);
                    item.timer += 1;
                    continue;
                }
                item.vx = 0.0;
                item.vy = 0.0;
                item.state = ManagedItemState::Default;
            } else if item.state == ManagedItemState::AutoCollect || poc_active {
                if !player_spawning {
                    let ang = (player_y - item.y).atan2(player_x - item.x);
                    item.vx = ang.cos() * collect_speed;
                    item.vy = ang.sin() * collect_speed;
                    item.state = ManagedItemState::AutoCollect;
                    if border_active {
                        item.border_auto_collect = true;
                    }
                } else {
                    item.vy = -0.5;
                    item.state = ManagedItemState::Default;
                }
            } else {
                item.vx = 0.0;
                if item.vy < -2.2 {
                    item.vy = -2.2;
                }
            }
            item.x += item.vx;
            item.y += item.vy;
            item.vy = (item.vy + 0.03).min(3.0);
            item.timer += 1;
        }
    }

    #[must_use]
    pub fn get(&self, idx: usize) -> Option<&ManagedItem> {
        self.items.get(idx)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        full_power_bonus, power_tier, should_poc_autocollect, ItemPool, ManagedItemState,
        ManagedItemType,
    };
    use crate::core::rng::Rng;
    use crate::game::Difficulty;

    #[test]
    fn full_power_converts_power_items_to_cherry() {
        let mut pool = ItemPool::new();
        let mut rng = Rng::new(7);
        let idx = pool
            .spawn(
                100.0,
                50.0,
                ManagedItemType::PowerSmall,
                ManagedItemState::Default,
                128,
                &mut rng,
            )
            .expect("pool has free slot");
        let item = pool.get(idx).expect("spawned item exists");
        assert_eq!(item.item_type, ManagedItemType::Cherry);
    }

    #[test]
    fn poc_autocollect_rules_match_item_manager_cpp() {
        assert!(!should_poc_autocollect(64, Difficulty::Normal, 80.0, 120.0, false));
        assert!(should_poc_autocollect(128, Difficulty::Normal, 80.0, 120.0, false));
        assert!(should_poc_autocollect(0, Difficulty::Extra, 80.0, 120.0, false));
        assert!(should_poc_autocollect(0, Difficulty::Normal, 350.0, 120.0, true));
    }

    #[test]
    fn power_tiers_and_full_power_bonus_clamping() {
        assert_eq!(power_tier(0), 0);
        assert_eq!(power_tier(8), 1);
        assert_eq!(power_tier(128), 8);
        assert_eq!(full_power_bonus(0), 10);
        assert_eq!(full_power_bonus(30), 51200);
        assert_eq!(full_power_bonus(99), 51200);
    }

    #[test]
    fn point_and_cherry_item_scores_match_item_manager_cpp() {
        assert_eq!(
            super::point_item_score(100.0, 128.0, false, 0, 0),
            50_000
        );
        assert_eq!(
            super::point_item_score(138.0, 128.0, false, 0, 0),
            49_000
        );
        assert_eq!(
            super::point_item_score(200.0, 128.0, true, 60_000, 0),
            60_000
        );
        assert_eq!(
            super::point_item_score(138.0, 128.0, false, 60_000, 0),
            51_000
        );
        assert_eq!(super::cherry_item_score(100.0, 128.0, false), 50_000);
        assert_eq!(super::cherry_item_score(138.0, 128.0, false), 49_000);
        assert_eq!(super::cherry_item_score(250.0, 128.0, true), 50_000);
        assert_eq!(super::MAX_ITEMS, 1100);
    }

    #[test]
    fn item_pool_moves_before_applying_gravity() {
        let mut pool = ItemPool::new();
        let mut rng = Rng::new(1);
        let idx = pool
            .spawn(
                100.0,
                100.0,
                ManagedItemType::Point,
                ManagedItemState::Default,
                0,
                &mut rng,
            )
            .expect("pool has free slot");
        pool.update(192.0, 380.0, false, 7.5, false, false);
        let item = pool.get(idx).expect("spawned item exists");
        // Initial vy is -2.2; ItemManager.cpp:180 adds velocity before +0.03 gravity.
        assert!((item.y - 97.8).abs() < 1e-4);
        assert!((item.vy - (-2.17)).abs() < 1e-4);
    }
}
