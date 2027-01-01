//! How this device itself is turned, such as a phone, from its sensors.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

const FOLDER: &str = "/sys/bus/iio/devices";
const G: f32 = 9.806_65;
/// How often they are read
const PACE: Duration = Duration::from_millis(16);

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Motion {
    /// As in [`byo_pads::state::State`], for a device that is held upright
    pub gyro: Option<[f32; 3]>,
    pub accelerometer: Option<[f32; 3]>,
}

/// Where the three axes of a sensor are, and what to multiply them with
struct Sensor {
    axes: [PathBuf; 3],
    scale: f32,
    /// How it is built in: three rows of three
    mount: [f32; 9],
}

#[derive(Default)]
pub struct Sensors {
    gyro: Option<Sensor>,
    accelerometer: Option<Sensor>,
}

fn number(path: &Path) -> Option<f32> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

const STRAIGHT: [f32; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];

fn mount(text: &str) -> Option<[f32; 9]> {
    let all = text.split([',', ';']).map(|n| n.trim().parse().ok());
    all.collect::<Option<Vec<f32>>>()?.try_into().ok()
}

impl Sensor {
    fn find(folder: &Path, name: &str) -> Option<Self> {
        let axes = ["x", "y", "z"].map(|axis| folder.join(format!("in_{name}_{axis}_raw")));
        let of = |file: &str| {
            let own = folder.join(format!("in_{name}_{file}"));
            own.exists().then_some(own)
        };
        let matrix = of("mount_matrix").or_else(|| Some(folder.join("in_mount_matrix")));
        let matrix = matrix.and_then(|p| mount(&fs::read_to_string(p).ok()?));
        axes.iter().all(|a| a.exists()).then(|| Self {
            axes,
            scale: of("scale").and_then(|p| number(&p)).unwrap_or(1.0),
            mount: matrix.unwrap_or(STRAIGHT),
        })
    }

    fn read(&self) -> Option<[f32; 3]> {
        let all = self.axes.each_ref().map(|path| number(path));
        let [x, y, z] = [all[0]?, all[1]?, all[2]?].map(|v| v * self.scale);
        let row = |i: usize| self.mount[i] * x + self.mount[i + 1] * y + self.mount[i + 2] * z;
        Some([row(0), row(3), row(6)])
    }
}

impl Sensors {
    pub fn find() -> Self {
        Self::find_in(Path::new(FOLDER))
    }

    fn find_in(folder: &Path) -> Self {
        let mut all = Self::default();
        for device in fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = device.path();
            let gyro = all.gyro.take();
            all.gyro = gyro.or_else(|| Sensor::find(&path, "anglvel"));
            let accelerometer = all.accelerometer.take();
            all.accelerometer = accelerometer.or_else(|| Sensor::find(&path, "accel"));
        }
        all
    }

    pub fn is_empty(&self) -> bool {
        self.gyro.is_none() && self.accelerometer.is_none()
    }

    pub fn read(&self) -> Motion {
        // A device that lies on a table says that z is up, and one that is upright y. Ours is the same as that of a controller that is
        // held like the screen.
        let of = |sensor: &Option<Sensor>, unit: f32| {
            let all = sensor.as_ref()?.read()?;
            Some(all.map(|v| v / unit))
        };
        Motion {
            gyro: of(&self.gyro, 1.0_f32.to_radians()),
            accelerometer: of(&self.accelerometer, G),
        }
    }
}

/// Reads them until it is dropped.
pub struct Reading(Arc<AtomicBool>);

impl Drop for Reading {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

pub fn start<T: Send + 'static>(
    sensors: Sensors,
    sender: mpsc::Sender<T>,
    wrap: impl Fn(Motion) -> T + Send + 'static,
) -> Reading {
    let is_over = Arc::new(AtomicBool::new(false));
    let seen = is_over.clone();
    std::thread::spawn(move || {
        while !seen.load(Ordering::Relaxed) && sender.send(wrap(sensors.read())).is_ok() {
            std::thread::sleep(PACE);
        }
    });
    Reading(is_over)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sensors_of_a_phone() {
        let folder = std::env::temp_dir().join(format!("byo-iio-{}", std::process::id()));
        let device = folder.join("iio:device0");
        fs::create_dir_all(&device).unwrap();
        for (name, text) in [
            ("in_accel_x_raw", "0"),
            ("in_accel_y_raw", "0"),
            ("in_accel_z_raw", "1000\n"),
            ("in_accel_scale", "0.00980665\n"),
            ("in_accel_mount_matrix", "1, 0, 0; 0, 0, 1; 0, -1, 0\n"),
        ] {
            fs::write(device.join(name), text).unwrap();
        }
        let sensors = Sensors::find_in(&folder);
        let motion = sensors.read();
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(motion.gyro, None);
        let [x, y, z] = motion.accelerometer.unwrap();
        assert!(x.abs() < 1e-4 && (y - 1.0).abs() < 1e-4 && z.abs() < 1e-4);
    }
}
