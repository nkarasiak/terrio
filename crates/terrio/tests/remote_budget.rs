// SPDX-FileCopyrightText: Copyright (c) 2026 Qiusheng Wu and Terrio contributors
// SPDX-License-Identifier: MIT

//! The requests and bytes that remote reads take, from a local port, against the table in
//! `tests/data/remote_budget.txt`: a COG, Zarr stores, a GeoParquet file and a FlatGeobuf file
//! opened by URL. Any change fails the test, so a pull request that changes them updates the table,
//! and its diff shows what it saves or costs. Write the table again with
//! `TERRIO_UPDATE_REMOTE_BUDGET=1 cargo test -p terrio --features remote --test remote_budget`.
//!
//! Each case has its own server, so caches start cold, and runs on one thread, so the counts are
//! exact.

// Without `gdal`: GDAL builds may send reads through GDAL, and the table is of terrio's own readers.
#![cfg(all(
    not(target_family = "wasm"),
    feature = "remote",
    feature = "geotiff",
    feature = "zarr",
    feature = "parquet",
    feature = "flatgeobuf",
    not(feature = "gdal")
))]

#[path = "common/serve.rs"]
mod serve;
use std::path::Path;
use std::sync::atomic::Ordering;
use terrio::vector::Coord;
use terrio::{
    DataType, Feature, FieldDef, FieldType, FieldValue, Geometry, Layer, Raster, RasterConfig, RasterDataset, VectorOpenOptions, Window,
    WindowOptions,
};

const SIDE: usize = 2048;
const BUDGET: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/remote_budget.txt");

/// A `SIDE` × `SIDE` UInt16 raster of noise.
fn noise(bands: usize) -> RasterDataset {
    let values: Vec<f64> = (0..(SIDE * SIDE * bands) as u64).map(|i| ((i.wrapping_mul(2_654_435_761) >> 9) % 4000) as f64).collect();
    let cfg = RasterConfig { cols: SIDE, rows: SIDE, bands, data_type: DataType::U16, ..Default::default() };
    let mut ds = RasterDataset::new(Raster::from_data(cfg, values).unwrap(), false);
    ds.set_geo_transform([0.0, 1.0, 0.0, SIDE as f64, 0.0, -1.0]);
    ds
}

fn write_raster(ds: &RasterDataset, path: &Path, options: terrio::RasterWriteOptions) {
    terrio::write_raster_dataset(ds, path.to_str().unwrap(), &options).unwrap();
}

/// 65,536 squares on a 256 × 256 grid over the raster, with an integer and a text field.
fn squares() -> Layer {
    let mut layer = Layer::new("squares").with_crs_epsg(32631);
    layer.add_field(FieldDef::new("id", FieldType::Integer));
    layer.add_field(FieldDef::new("name", FieldType::Text));
    let cell = SIDE as f64 / 256.0;
    for k in 0..256 * 256 {
        let (x, y) = ((k % 256) as f64 * cell, (k / 256) as f64 * cell);
        let ring = vec![Coord::xy(x, y), Coord::xy(x + cell, y), Coord::xy(x + cell, y + cell), Coord::xy(x, y + cell), Coord::xy(x, y)];
        let attributes = vec![FieldValue::Integer(k as i64), FieldValue::Text(format!("square {k}"))];
        layer.features.push(Feature { fid: k as u64, geometry: Some(Geometry::polygon(ring, vec![])), attributes });
    }
    layer
}

fn inputs(dir: &Path) {
    let cog = terrio::RasterWriteOptions {
        driver: Some(terrio::formats::RasterDriver::Cog),
        tile_size: Some(256),
        compression: Some("DEFLATE".into()),
        ..Default::default()
    };
    write_raster(&noise(4), &dir.join("cog.tif"), cog);
    let zarr = |shard: Option<&str>| {
        let mut o = terrio::RasterWriteOptions::default();
        o.creation_options.extend([("FORMAT".to_string(), "ZARR_V3".to_string()), ("BLOCKSIZE".to_string(), "256,256".to_string())]);
        o.creation_options.extend(shard.map(|s| ("SHARD_SIZE".to_string(), s.to_string())));
        o
    };
    write_raster(&noise(1), &dir.join("chunks.zarr"), zarr(None));
    write_raster(&noise(1), &dir.join("shards.zarr"), zarr(Some("1024,1024")));
    let mut parquet = terrio::VectorWriteOptions::default();
    parquet.parquet.row_group_size = 1024;
    terrio::write_vector(&[squares()], dir.join("squares.parquet").to_str().unwrap(), &parquet).unwrap();
    terrio::write_vector(&[squares()], dir.join("squares.fgb").to_str().unwrap(), &Default::default()).unwrap();
}

fn window(url: &str, window: Window, bands: Vec<usize>, overview: Option<usize>) {
    let mut raster = terrio::open_raster_lazy(url).unwrap();
    raster.read_window(window, &WindowOptions { bands, overview }).unwrap();
}

/// The features of `url` in the bounding box, or all of them.
fn features(url: &str, bbox: Option<(f64, f64, f64, f64)>) -> usize {
    let options = VectorOpenOptions { spatial_filter: bbox, ..Default::default() };
    terrio::open_vector(url, &options).unwrap().layers[0].features.len()
}

/// A bounding box over 8 × 8 squares near the centre.
const BBOX: Option<(f64, f64, f64, f64)> = Some((1000.0, 1000.0, 1060.0, 1060.0));

type Case = (&'static str, &'static str, fn(&str));

fn cases() -> Vec<Case> {
    vec![
        ("cog_open", "cog.tif", |u| drop(terrio::open_raster_lazy(u).unwrap())),
        ("cog_tile", "cog.tif", |u| window(u, Window::new(0, 0, 256, 256), vec![1], None)),
        ("cog_tile_4_bands", "cog.tif", |u| window(u, Window::new(0, 0, 256, 256), vec![1, 2, 3, 4], None)),
        ("cog_window_9_tiles", "cog.tif", |u| window(u, Window::new(200, 200, 600, 600), vec![1], None)),
        ("cog_overview_whole", "cog.tif", |u| window(u, Window::new(0, 0, 512, 512), vec![1], Some(1))),
        ("zarr_open", "chunks.zarr", |u| drop(terrio::open_raster_lazy(u).unwrap())),
        ("zarr_chunk", "chunks.zarr", |u| window(u, Window::new(0, 0, 256, 256), vec![1], None)),
        ("zarr_window_9_chunks", "chunks.zarr", |u| window(u, Window::new(200, 200, 600, 600), vec![1], None)),
        ("zarr_sharded_chunk", "shards.zarr", |u| window(u, Window::new(0, 0, 256, 256), vec![1], None)),
        ("zarr_sharded_window_9_chunks", "shards.zarr", |u| window(u, Window::new(200, 200, 600, 600), vec![1], None)),
        ("zarr_sharded_overlapping_windows", "shards.zarr", |u| {
            // Two reads of one open store, in the same shard: its index and chunks are not fetched twice.
            let mut raster = terrio::open_raster_lazy(u).unwrap();
            for x in [0, 128] {
                raster.read_window(Window::new(x, 0, 512, 512), &WindowOptions { bands: vec![1], overview: None }).unwrap();
            }
        }),
        ("zarr_sharded_clone", "shards.zarr", |u| {
            // As the Python and JavaScript bindings read overlapping windows: through a clone of the
            // open store, which shares its shard indexes, or a second open where there is no clone.
            let mut raster = terrio::open_raster_lazy(u).unwrap();
            let mut clone = raster.try_clone_pinned().unwrap_or_else(|| terrio::open_raster_lazy(u).unwrap());
            raster.read_window(Window::new(0, 0, 512, 512), &WindowOptions { bands: vec![1], overview: None }).unwrap();
            clone.read_window(Window::new(128, 0, 512, 512), &WindowOptions { bands: vec![1], overview: None }).unwrap();
        }),
        ("parquet_layers", "squares.parquet", |u| assert_eq!(terrio::list_layers(u).unwrap().len(), 1)),
        ("parquet_bbox", "squares.parquet", |u| assert!(features(u, BBOX) >= 64)),
        ("parquet_all", "squares.parquet", |u| assert_eq!(features(u, None), 256 * 256)),
        ("fgb_layers", "squares.fgb", |u| assert_eq!(terrio::list_layers(u).unwrap().len(), 1)),
        ("fgb_bbox", "squares.fgb", |u| assert!(features(u, BBOX) >= 64)),
        ("fgb_all", "squares.fgb", |u| assert_eq!(features(u, None), 256 * 256)),
    ]
}

/// The total size of a file, or of a store's files.
fn size(path: &Path) -> u64 {
    if path.is_dir() {
        std::fs::read_dir(path).unwrap().map(|e| size(&e.unwrap().path())).sum()
    } else {
        std::fs::metadata(path).unwrap().len()
    }
}

#[test]
fn remote_reads_take_the_requests_and_bytes_of_the_table() {
    terrio::set_max_threads(1).unwrap();
    let dir = tempfile::tempdir().unwrap();
    inputs(dir.path());
    let mut table = String::from("# case requests bytes: written by tests/remote_budget.rs\n");
    for (name, file, read) in cases() {
        let (url, requests, sent) = serve::serve(dir.path().to_path_buf());
        read(&format!("{url}/{file}"));
        let counts = (requests.load(Ordering::SeqCst), sent.load(Ordering::SeqCst));
        // Nothing may still be on its way: a request after the read would make the count vary.
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert_eq!(counts, (requests.load(Ordering::SeqCst), sent.load(Ordering::SeqCst)), "{name}: requests after the read");
        let whole = size(&dir.path().join(file));
        // At most one download of the file, whatever the case.
        assert!(counts.1 <= whole, "{name}: {} bytes of a {whole}-byte file", counts.1);
        if !name.ends_with("_all") && !name.ends_with("_layers") {
            // A window or a bounding box: the case measures what it skips, not a download.
            // Listing layers is kept as it is, whole downloads included, so that a fix shows.
            assert!(counts.1 * 2 < whole, "{name}: {} of {whole} bytes", counts.1);
        }
        table.push_str(&format!("{name} {} {}\n", counts.0, counts.1));
    }
    if std::env::var_os("TERRIO_UPDATE_REMOTE_BUDGET").is_some() {
        std::fs::write(BUDGET, &table).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(BUDGET).unwrap_or_default();
    if table != expected {
        panic!(
            "remote reads changed (requests and bytes per case):\n--- {BUDGET}\n{expected}+++ now\n{table}\nIf the change is intended, write the table again with TERRIO_UPDATE_REMOTE_BUDGET=1."
        );
    }
}
