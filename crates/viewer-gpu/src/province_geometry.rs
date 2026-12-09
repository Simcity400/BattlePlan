use content_reader_map::map::MapData;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProvinceGeometry {
    pub width: u32,
    centroids: Vec<Option<[i32; 2]>>,
    pixels: Vec<u32>,
    pub borders: BTreeMap<(u32, u32), Vec<[i32; 2]>>,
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
            let row_start = row * width;
            let row_slice = &map.province_ids[row_start..row_start + width];
            let z = (height - 1 - row) as u32;
            let below_slice = (row + 1 < height).then(|| &map.province_ids[row_start + width..row_start + 2 * width]);
            for column in 0..width {
                let id = row_slice[column];
                let entry = &mut sums[id as usize];
                entry.0 += column as u64;
                entry.1 += u64::from(z);
                entry.2 += 1;
                let right_col = if column + 1 < width { column + 1 } else { 0 };
                let right = row_slice[right_col];
                if right != id {
                    edge_pixels.push((id, right, z, column as u32));
                    edge_pixels.push((right, id, z, right_col as u32));
                }
                if let Some(below_row) = below_slice {
                    let below = below_row[column];
                    if below != id {
                        edge_pixels.push((id, below, z, column as u32));
                        edge_pixels.push((below, id, z - 1, column as u32));
                    }
                }
            }
        }
        edge_pixels.sort_unstable();
        edge_pixels.dedup();
        let mut ranges: Vec<((u32, u32), usize, usize)> = Vec::new();
        let mut offset = 0;
        while offset < edge_pixels.len() {
            let (a, b, _, _) = edge_pixels[offset];
            let count = edge_pixels[offset..].partition_point(|p| (p.0, p.1) == (a, b));
            ranges.push(((a, b), offset, offset + count));
            offset += count;
        }
        let sorted_borders = viewer_runtime::parallel::map(&ranges, |&(key, start, end)| {
            let points: Vec<[f32; 2]> = edge_pixels[start..end]
                .iter()
                .map(|p| [p.3 as f32, p.2 as f32])
                .collect();
            let sorted = sort_edge_pixels(&points)
                .into_iter()
                .map(|p| [p[0] as i32, p[1] as i32])
                .collect::<Vec<_>>();
            (key, sorted)
        });
        let borders: BTreeMap<(u32, u32), Vec<[i32; 2]>> = sorted_borders.into_iter().collect();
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

    pub fn encode(&self, out: &mut viewer_runtime::disk_cache::BinWriter) {
        out.u32(self.width);
        out.usize(self.centroids.len());
        for entry in &self.centroids {
            match entry {
                Some([x, z]) => {
                    out.bool(true);
                    out.i32(*x);
                    out.i32(*z);
                }
                None => out.bool(false),
            }
        }
        out.u32_slice(&self.pixels);
        out.usize(self.borders.len());
        for (&(a, b), pts) in &self.borders {
            out.u32(a);
            out.u32(b);
            out.usize(pts.len());
            for &[x, z] in pts {
                out.i32(x);
                out.i32(z);
            }
        }
        out.usize(self.centers.centers.len());
        for (&province, &[x, z]) in &self.centers.centers {
            out.u32(province);
            out.i64(x);
            out.i64(z);
        }
    }

    pub fn decode(input: &mut viewer_runtime::disk_cache::BinReader<'_>) -> Option<Self> {
        let width = input.u32()?;
        let centroid_count = input.usize()?;
        let mut centroids = Vec::with_capacity(centroid_count);
        for _ in 0..centroid_count {
            if input.bool()? {
                centroids.push(Some([input.i32()?, input.i32()?]));
            } else {
                centroids.push(None);
            }
        }
        let pixels = input.vec_u32()?;
        let border_count = input.usize()?;
        let mut borders = BTreeMap::new();
        for _ in 0..border_count {
            let a = input.u32()?;
            let b = input.u32()?;
            let pt_count = input.usize()?;
            let mut pts = Vec::with_capacity(pt_count);
            for _ in 0..pt_count {
                pts.push([input.i32()?, input.i32()?]);
            }
            borders.insert((a, b), pts);
        }
        let center_count = input.usize()?;
        let mut centers = BTreeMap::new();
        for _ in 0..center_count {
            let province = input.u32()?;
            centers.insert(province, [input.i64()?, input.i64()?]);
        }
        Some(Self {
            width,
            centroids,
            pixels,
            borders,
            centers: Centers { centers },
        })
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
    let mut unique: Vec<(i32, i32)> = points.iter().map(|p| (p[1] as i32, p[0] as i32)).collect();
    unique.sort_unstable();
    unique.dedup();
    let seed = points
        .iter()
        .enumerate()
        .min_by_key(|(_, p)| {
            let px = p[0] as i32;
            let pz = p[1] as i32;
            let start = unique.partition_point(|&(uz, _)| uz < pz - 4);
            let mut count = 0usize;
            for &(uz, ux) in &unique[start..] {
                if uz > pz + 4 {
                    break;
                }
                if (ux - px).abs() + (uz - pz).abs() < 5 {
                    count += 1;
                }
            }
            count
        })
        .unwrap()
        .0;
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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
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

#[cfg(test)]
mod tests;
