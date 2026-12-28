//! پخش فیلم روی تلویزیون همان خانه، بدون نصب چیزی روی آن.
//!
//! بیشتر تلویزیون‌های هوشمند (سامسونگ، ال‌جی، سونی و …) در شبکهٔ خانه خودشان را با UPnP
//! معرفی می‌کنند و نشانی یک فیلم را می‌پذیرند (DLNA). این crate تلویزیون‌ها را پیدا می‌کند
//! ([`look`])، فیلم و زیرنویس را فقط به همان تلویزیون می‌دهد و پخش آن را در یک نخ جدا
//! می‌گرداند ([`Screen`]). از پخش‌کننده و رابط چیزی نمی‌داند.

mod control;
mod find;
mod plan;
mod screen;
mod serve;
mod words;

pub use find::{Tv, look};
pub use plan::{Film, Why, plays};
pub use screen::{Phase, Reel, Screen, Source, Status};
pub use serve::Pour;
