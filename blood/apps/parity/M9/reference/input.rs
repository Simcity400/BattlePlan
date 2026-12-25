use crate::Read;
use std::{fs, io};
use viewer_gpu::camera::{Camera, Free, Lens, Pose};

pub struct Input { pub bytes: Vec<u8>, pub at: usize }
impl Input {
    pub fn open(path: &str) -> io::Result<Self> { Ok(Self { bytes: fs::read(path)?, at: 0 }) }
    pub fn u(&mut self) -> u32 { self.at += 4; u32::from_le_bytes(self.bytes[self.at - 4..self.at].try_into().unwrap()) }
    pub fn f(&mut self) -> f32 { f32::from_bits(self.u()) }
    pub fn many<const N: usize>(&mut self) -> [f32; N] { std::array::from_fn(|_| self.f()) }
    pub fn take(&mut self, count: usize) -> &[u8] { self.at += count; &self.bytes[self.at - count..self.at] }
    pub fn text(&mut self) -> String { let count = self.u() as usize; let own = String::from_utf8(self.take(count).to_vec()).unwrap(); self.at = self.at.next_multiple_of(4); own }
    pub fn texts(&mut self) -> Vec<String> { (0..self.u()).map(|_| self.text()).collect() }
    pub fn words(&mut self) -> Vec<u32> { (0..self.u()).map(|_| self.u()).collect() }
    pub fn camera(&mut self, read: &Read) -> (Camera, [u32; 2]) {
        let center = self.many::<2>();
        let height = self.f();
        let free = self.u();
        let [yaw, pitch, roll, fov_y, near, far] = self.many::<6>();
        let size = [self.u(), self.u()];
        let pose = if free == 0 { Pose::Map } else { Pose::Free(Free { roll, ..Free::new(yaw, pitch, Lens { fov_y, near, far }) }) };
        (Camera { center, height, map: read.size, defines: read.defines, pose }, size)
    }
}
