use content_reader_map::map::MapData;
use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BorderPixels {
    keys: Vec<(u32, u32)>,
    ends: Vec<u32>,
    points: Vec<[u16; 2]>,
}

impl BorderPixels {
    pub fn from_map(map: BTreeMap<(u32, u32), Vec<[i32; 2]>>) -> Self {
        let mut keys = Vec::with_capacity(map.len());
        let mut ends = Vec::with_capacity(map.len());
        let total: usize = map.values().map(Vec::len).sum();
        let mut points = Vec::with_capacity(total);
        for (pair, list) in map {
            keys.push(pair);
            for [x, z] in list {
                points.push([
                    u16::try_from(x).expect("province border x fits in u16"),
                    u16::try_from(z).expect("province border z fits in u16"),
                ]);
            }
            ends.push(u32::try_from(points.len()).expect("border pixel count fits in u32"));
        }
        Self { keys, ends, points }
    }

    pub fn get(&self, pair: &(u32, u32)) -> Option<&[[u16; 2]]> {
        let index = self.keys.binary_search(pair).ok()?;
        let start = index.checked_sub(1).map_or(0, |prev| self.ends[prev] as usize);
        let end = self.ends[index] as usize;
        Some(&self.points[start..end])
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProvinceGeometry {
    pub width: u32,
    centroids: Vec<Option<[i32; 2]>>,
    pixels: Vec<u32>,
    pub borders: BorderPixels,
    pub centers: Centers,
}

impl ProvinceGeometry {
    pub fn build(map: &MapData) -> Self {
        let width = map.width as usize;
        let height = map.height as usize;
        let largest = map.province_ids.iter().copied().max().unwrap_or(0) as usize;
        let mut sums = vec![(0u64, 0u64, 0u64); largest + 1];
        let mut edge_pixels = Vec::new();
        for row in 0..height {
            for column in 0..width {
                let id = map.province_ids[row * width + column];
                let entry = &mut sums[id as usize];
                entry.0 += column as u64;
                entry.1 += (height - 1 - row) as u64;
                entry.2 += 1;
                let right = map.province_ids[row * width + (column + 1) % width];
                if right != id {
                    edge_pixels.push((id, right, (height - 1 - row) as u32, column as u32));
                    edge_pixels.push((
                        right,
                        id,
                        (height - 1 - row) as u32,
                        ((column + 1) % width) as u32,
                    ));
                }
                if row + 1 < height {
                    let below = map.province_ids[(row + 1) * width + column];
                    if below != id {
                        edge_pixels.push((id, below, (height - 1 - row) as u32, column as u32));
                        edge_pixels.push((below, id, (height - 2 - row) as u32, column as u32));
                    }
                }
            }
        }
        edge_pixels.sort_unstable();
        edge_pixels.dedup();
        let mut ranges: Vec<(u32, u32, usize, usize)> = Vec::new();
        let mut offset = 0;
        while offset < edge_pixels.len() {
            let (a, b, _, _) = edge_pixels[offset];
            let count = edge_pixels[offset..].partition_point(|p| (p.0, p.1) == (a, b));
            ranges.push((a, b, offset, offset + count));
            offset += count;
        }
        let sorted_groups: Vec<Vec<[u16; 2]>> = if ranges.len() >= 16 {
            let threads = std::thread::available_parallelism()
                .map_or(1, usize::from)
                .min(12)
                .min(ranges.len());
            let next = AtomicUsize::new(0);
            let edges_ref = &edge_pixels;
            let ranges_ref = &ranges;
            let mut slots: Vec<std::sync::Mutex<Vec<[u16; 2]>>> =
                (0..ranges.len()).map(|_| std::sync::Mutex::new(Vec::new())).collect();
            let slots_ref = &slots;
            std::thread::scope(|scope| {
                for _ in 0..threads {
                    scope.spawn(|| {
                        let mut points = Vec::new();
                        loop {
                            let idx = next.fetch_add(1, Ordering::Relaxed);
                            if idx >= ranges_ref.len() {
                                break;
                            }
                            let (_, _, start, end) = ranges_ref[idx];
                            points.clear();
                            points.extend(edges_ref[start..end].iter().map(|p| [p.3 as f32, p.2 as f32]));
                            let sorted = sort_edge_pixels(&points);
                            let packed: Vec<[u16; 2]> = sorted
                                .into_iter()
                                .map(|p| {
                                    [
                                        u16::try_from(p[0] as i32).expect("province border x fits in u16"),
                                        u16::try_from(p[1] as i32).expect("province border z fits in u16"),
                                    ]
                                })
                                .collect();
                            *slots_ref[idx].lock().unwrap_or_else(|e| e.into_inner()) = packed;
                        }
                    });
                }
            });
            slots
                .drain(..)
                .map(|m| m.into_inner().unwrap_or_else(|e| e.into_inner()))
                .collect()
        } else {
            ranges
                .iter()
                .map(|&(_, _, start, end)| {
                    let points: Vec<_> = edge_pixels[start..end]
                        .iter()
                        .map(|p| [p.3 as f32, p.2 as f32])
                        .collect();
                    sort_edge_pixels(&points)
                        .into_iter()
                        .map(|p| {
                            [
                                u16::try_from(p[0] as i32).expect("province border x fits in u16"),
                                u16::try_from(p[1] as i32).expect("province border z fits in u16"),
                            ]
                        })
                        .collect()
                })
                .collect()
        };
        let mut border_keys = Vec::with_capacity(ranges.len());
        let mut border_ends = Vec::with_capacity(ranges.len());
        let mut border_points = Vec::with_capacity(edge_pixels.len());
        for ((a, b, _, _), packed) in ranges.into_iter().zip(sorted_groups) {
            border_keys.push((a, b));
            border_points.extend(packed);
            border_ends.push(
                u32::try_from(border_points.len()).expect("border pixel count fits in u32"),
            );
        }
        border_keys.shrink_to_fit();
        border_ends.shrink_to_fit();
        border_points.shrink_to_fit();
        let borders = BorderPixels {
            keys: border_keys,
            ends: border_ends,
            points: border_points,
        };
        let pixels = sums.iter().map(|entry| entry.2 as u32).collect();
        let centroids: Vec<Option<[i32; 2]>> = sums
            .into_iter()
            .map(|(sx, sy, count)| {
                (count > 0).then(|| {
                    let count = count as u32 as i32;
                    [
                        (sx as u32 as i32).wrapping_div(count),
                        (sy as u32 as i32).wrapping_div(count),
                    ]
                })
            })
            .collect();
        Self {
            width: map.width,
            centers: Centers::build(map, &centroids),
            centroids,
            pixels,
            borders,
        }
    }

    pub fn pixel_count(&self, province: u32) -> Option<u32> {
        self.pixels.get(province as usize).copied()
    }

    pub fn centroid(&self, province: u32) -> Option<[f32; 2]> {
        self.pixel_centroid(province)
            .map(|[x, z]| [x as f32, z as f32])
    }

    pub fn map_position(&self, province: u32) -> Option<[i32; 2]> {
        self.pixel_centroid(province)
    }

    fn pixel_centroid(&self, province: u32) -> Option<[i32; 2]> {
        self.centroids.get(province as usize).copied().flatten()
    }

    pub fn provinces(&self) -> usize {
        self.centroids.iter().flatten().count()
    }
}

pub fn sort_edge_pixels(points: &[[f32; 2]]) -> Vec<[f32; 2]> {
    if points.len() < 2 {
        return points.to_vec();
    }
    let mut min_x = i32::MAX;
    let mut max_x = i32::MIN;
    let mut min_z = i32::MAX;
    let mut max_z = i32::MIN;
    for p in points {
        let x = p[0] as i32;
        let z = p[1] as i32;
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_z = min_z.min(z);
        max_z = max_z.max(z);
    }
    let w = (max_x as i64 - min_x as i64 + 1) as usize;
    let h = (max_z as i64 - min_z as i64 + 1) as usize;
    let seed = if w.saturating_mul(h) <= 131_072 {
        let mut grid = vec![false; w * h];
        for p in points {
            let x = (p[0] as i32 - min_x) as usize;
            let z = (p[1] as i32 - min_z) as usize;
            grid[z * w + x] = true;
        }
        points
            .iter()
            .enumerate()
            .min_by_key(|(_, p)| {
                let cx = p[0] as i32 - min_x;
                let cz = p[1] as i32 - min_z;
                let mut count = 0u32;
                let dz_lo = (-4).max(-cz);
                let dz_hi = 4.min(h as i32 - 1 - cz);
                for dz in dz_lo..=dz_hi {
                    let rem = 4 - dz.abs();
                    let dx_lo = (-rem).max(-cx);
                    let dx_hi = rem.min(w as i32 - 1 - cx);
                    let row = (cz + dz) as usize * w;
                    for dx in dx_lo..=dx_hi {
                        if grid[row + (cx + dx) as usize] {
                            count += 1;
                        }
                    }
                }
                count
            })
            .unwrap()
            .0
    } else {
        let pixels: HashSet<_> = points.iter().map(|p| (p[0] as i32, p[1] as i32)).collect();
        points
            .iter()
            .enumerate()
            .min_by_key(|(_, p)| {
                let cx = p[0] as i32;
                let cz = p[1] as i32;
                let mut count = 0u32;
                for dz in -4i32..=4 {
                    let rem = 4 - dz.abs();
                    for dx in -rem..=rem {
                        if pixels.contains(&(cx + dx, cz + dz)) {
                            count += 1;
                        }
                    }
                }
                count
            })
            .unwrap()
            .0
    };
    let mut remaining = points.to_vec();
    let mut out = vec![remaining.swap_remove(seed)];
    let squared = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2);
    while !remaining.is_empty() {
        let mut tail = (0, f32::MAX);
        let mut head = (0, f32::MAX);
        for (i, &p) in remaining.iter().enumerate() {
            let dt = squared(p, *out.last().unwrap());
            let dh = squared(p, out[0]);
            if dt < tail.1 {
                tail = (i, dt);
            }
            if dh < dt - 0.001 && dh < head.1 {
                head = (i, dh);
            }
        }
        let index = if head.1 < tail.1 {
            out.reverse();
            head.0
        } else {
            tail.0
        };
        out.push(remaining.swap_remove(index));
    }
    out
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Centers {
    pub centers: BTreeMap<u32, [i64; 2]>,
}

impl Centers {
    pub fn build(map: &MapData, centroids: &[Option<[i32; 2]>]) -> Self {
        let mut centers = BTreeMap::new();
        let largest = map.province_ids.iter().copied().max().unwrap_or(0) as usize;
        let mut candidates = vec![None; largest + 1];
        for (province, centroid) in centroids.iter().enumerate() {
            let Some(centroid) = centroid else { continue };
            if province == 0 || province > largest {
                continue;
            }
            let centroid = centroid.map(i64::from);
            if province_at(map, centroid) == province as u32 {
                centers.insert(province as u32, centroid);
            } else {
                candidates[province] = Some((centroid, i64::MAX, None));
            }
        }
        if candidates.iter().any(Option::is_some) {
            for z in 0..map.height {
                let row = (map.height - 1 - z) as usize * map.width as usize;
                for x in 0..map.width {
                    let province = map.province_ids[row + x as usize];
                    let Some((centroid, distance, closest)) = &mut candidates[province as usize]
                    else {
                        continue;
                    };
                    let point = [i64::from(x), i64::from(z)];
                    let next = (point[0] - centroid[0]).abs() + (point[1] - centroid[1]).abs();
                    if next < *distance {
                        *distance = next;
                        *closest = Some(point);
                    }
                }
            }
        }
        centers.extend(
            candidates
                .into_iter()
                .enumerate()
                .filter_map(|(province, candidate)| {
                    candidate?.2.map(|point| (province as u32, point))
                }),
        );
        Self { centers }
    }
}

pub fn province_at(map: &MapData, [x, z]: [i64; 2]) -> u32 {
    if x < 0 || z < 0 || x >= i64::from(map.width) || z >= i64::from(map.height) {
        return 0;
    }
    let row = map.height as usize - 1 - z as usize;
    map.province_ids[row * map.width as usize + x as usize]
}
