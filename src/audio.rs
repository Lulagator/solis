//! Hoparlör ve mikrofon seviyesi. Değişiklikleri Windows haber verir.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ};
use windows::core::{GUID, HRESULT, HSTRING, IUnknown, Interface, PCWSTR, Result, implement, interface};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Level {
    /// Cihaz var mı?
    pub present: bool,
    /// 0 ile 1 arası.
    pub volume: f32,
    pub muted: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Device {
    Speaker,
    Microphone,
}

/// Bir cihazın bağlantısı. Cihaz değişince bırakılır, kaydı da silinir.
struct Endpoint {
    volume: IAudioEndpointVolume,
    callback: IAudioEndpointVolumeCallback,
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        let _ = unsafe { self.volume.UnregisterControlChangeNotify(&self.callback) };
    }
}

pub struct Audio {
    devices: Option<IMMDeviceEnumerator>,
    speaker: RefCell<Option<Endpoint>>,
    microphone: RefCell<Option<Endpoint>>,
    /// Varsayılan mikrofon bir programın sanal aygıtıysa onu besleyen gerçek mikrofonlar.
    /// Ne zaman arandığı ve bulunanlar.
    sources: RefCell<Option<(Instant, Vec<IAudioEndpointVolume>)>>,
    on_level: fn(),
}

impl Audio {
    /// `on_level` seviye değişince, `on_device` varsayılan cihaz değişince
    /// Windows'un bir iş parçacığında çağrılır.
    pub fn start(on_level: fn(), on_device: fn()) -> Self {
        let devices: Option<IMMDeviceEnumerator> = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
            .inspect_err(|e| crate::log(&format!("ses cihazları okunamıyor: {e}")))
            .ok();
        if let Some(devices) = &devices {
            let watcher: IMMNotificationClient = DeviceWatcher(on_device).into();
            // Program boyunca açık kalır.
            if let Err(e) = unsafe { devices.RegisterEndpointNotificationCallback(&watcher) } {
                crate::log(&format!("ses cihazları izlenemiyor: {e}"));
            }
            std::mem::forget(watcher);
        }
        let audio = Self { devices, speaker: RefCell::default(), microphone: RefCell::default(), sources: RefCell::default(), on_level };
        audio.reconnect();
        audio
    }

    /// Varsayılan cihazlara yeniden bağlanır.
    pub fn reconnect(&self) {
        self.speaker.replace(self.connect(eRender));
        self.microphone.replace(self.connect(eCapture));
        self.sources.take();
    }

    fn connect(&self, flow: EDataFlow) -> Option<Endpoint> {
        unsafe {
            // Cihaz takılı değilse hata döner, bu beklenen bir durum.
            let device = self.devices.as_ref()?.GetDefaultAudioEndpoint(flow, eMultimedia).ok()?;
            let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None).ok()?;
            let callback: IAudioEndpointVolumeCallback = LevelWatcher(self.on_level).into();
            volume.RegisterControlChangeNotify(&callback).ok()?;
            Some(Endpoint { volume, callback })
        }
    }

    fn with<T>(&self, device: Device, action: impl FnOnce(&IAudioEndpointVolume) -> Result<T>) -> Option<T> {
        let endpoint = match device {
            Device::Speaker => &self.speaker,
            Device::Microphone => &self.microphone,
        };
        endpoint.borrow().as_ref().and_then(|e| action(&e.volume).ok())
    }

    pub fn level(&self, device: Device) -> Level {
        self.with(device, |v| unsafe {
            Ok(Level { present: true, volume: v.GetMasterVolumeLevelScalar()?, muted: v.GetMute()?.as_bool() })
        })
        .unwrap_or_default()
    }

    /// Sesi açmak, kapalıysa sessizi de kaldırır.
    pub fn set(&self, device: Device, volume: f32) {
        let volume = volume.clamp(0.0, 1.0);
        self.with(device, |v| unsafe {
            if volume > 0.0 && v.GetMute()?.as_bool() {
                v.SetMute(false, std::ptr::null())?;
            }
            v.SetMasterVolumeLevelScalar(volume, std::ptr::null())
        });
        if device == Device::Microphone {
            // Program mikrofonu sonradan açmış olabilir: boşsa yine bakılır, ama
            // sürgü kayarken her adımda değil.
            let known = |(at, found): &(Instant, Vec<_>)| !found.is_empty() || at.elapsed() < Duration::from_secs(3);
            if !self.sources.borrow().as_ref().is_some_and(known) {
                self.sources.replace(Some((Instant::now(), self.sources().unwrap_or_default())));
            }
            for source in self.sources.borrow().iter().flat_map(|(_, found)| found) {
                let _ = unsafe { source.SetMasterVolumeLevelScalar(volume, std::ptr::null()) };
            }
        }
    }

    /// Sonar gibi programların sanal mikrofonu, kendisine yazılan seviyeyi kabul
    /// eder ama sese uygulamaz. Ses o programın dinlediği gerçek mikrofondan gelir.
    fn sources(&self) -> Result<Vec<IAudioEndpointVolume>> {
        let devices = self.devices.as_ref().ok_or_else(windows::core::Error::empty)?;
        let mut found = Vec::new();
        unsafe {
            let chosen = devices.GetDefaultAudioEndpoint(eCapture, eMultimedia)?;
            if !is_virtual(&chosen) {
                return Ok(found);
            }
            let maker = text(&chosen, &CARD);
            let processes = crate::apps::processes();
            let list = devices.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
            for i in 0..list.GetCount()? {
                let device = list.Item(i)?;
                if !is_virtual(&device) && listeners(&device, &processes).unwrap_or_default().iter().any(|program| makes(program, &maker)) {
                    found.push(device.Activate(CLSCTX_ALL, None)?);
                }
            }
        }
        Ok(found)
    }

    pub fn toggle_mute(&self, device: Device) {
        self.with(device, |v| unsafe { v.SetMute(!v.GetMute()?.as_bool(), std::ptr::null()) });
    }
}

/// Seçilebilecek ses çıkışı.
#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    pub id: String,
    /// "Kulaklık", "Hoparlör".
    pub name: String,
    /// Takılı olduğu ses kartı.
    pub card: String,
    pub chosen: bool,
}

const NAME: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 2 };
const CARD: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x026e516e_b814_414b_83cd_856d6fef4822), pid: 2 };

const BUS: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 24 };

fn text(device: &IMMDevice, key: &PROPERTYKEY) -> String {
    unsafe { device.OpenPropertyStore(STGM_READ).and_then(|store| store.GetValue(key)) }.map(|v| v.to_string()).unwrap_or_default()
}

/// Bir yuvaya takılı değil, bir program tarafından kurulmuş.
fn is_virtual(device: &IMMDevice) -> bool {
    text(device, &BUS).eq_ignore_ascii_case("ROOT")
}

/// Mikrofonu dinleyen programların dosya adları.
fn listeners(device: &IMMDevice, processes: &std::collections::HashMap<u32, (u32, String)>) -> Result<Vec<String>> {
    unsafe {
        let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
        let sessions = manager.GetSessionEnumerator()?;
        let mut names = Vec::new();
        for i in 0..sessions.GetCount()? {
            let session: IAudioSessionControl2 = sessions.GetSession(i)?.cast()?;
            if let Some((_, name)) = processes.get(&session.GetProcessId()?).filter(|_| session.GetState() != Ok(AudioSessionStateExpired)) {
                names.push(name.clone());
            }
        }
        Ok(names)
    }
}

/// "SteelSeriesSonar.exe", "SteelSeries Sonar Virtual Audio Device"ı kuran programdır:
/// adları aynı sözcükle başlar.
fn makes(program: &str, device: &str) -> bool {
    let plain = |text: &str| text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let (program, first) = (plain(program), plain(device.split_whitespace().next().unwrap_or_default()));
    first.chars().count() >= 4 && program.starts_with(&first)
}

impl Audio {
    pub fn outputs(&self) -> Vec<Output> {
        let read = || -> Result<Vec<Output>> {
            unsafe {
                let devices = self.devices.as_ref().ok_or_else(windows::core::Error::empty)?;
                let chosen = devices.GetDefaultAudioEndpoint(eRender, eMultimedia).and_then(|d| id(&d)).unwrap_or_default();
                let list = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
                let mut outputs = Vec::new();
                for i in 0..list.GetCount()? {
                    let device = list.Item(i)?;
                    let store = device.OpenPropertyStore(STGM_READ)?;
                    let text = |key| store.GetValue(key).map(|v| v.to_string()).unwrap_or_default();
                    let id = id(&device)?;
                    outputs.push(Output { chosen: id == chosen, id, name: text(&NAME), card: text(&CARD) });
                }
                Ok(outputs)
            }
        };
        read().unwrap_or_default()
    }

    /// Ses çıkışını bütün uygulamalar için değiştirir.
    pub fn choose(&self, id: &str) {
        let id = HSTRING::from(id);
        let set = || -> Result<()> {
            unsafe {
                let policy: IPolicyConfig = CoCreateInstance(&POLICY, None, CLSCTX_ALL)?;
                // Aramalar için ayrı bir cihaz seçilmişse (Sonar Chat gibi) ona dokunma.
                let list: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
                let current = |role| list.GetDefaultAudioEndpoint(eRender, role).and_then(|d| self::id(&d)).ok();
                let together = current(eCommunications) == current(eMultimedia);
                for role in [eConsole, eMultimedia, eCommunications] {
                    if role == eCommunications && !together {
                        continue;
                    }
                    policy.set_default_endpoint(PCWSTR(id.as_ptr()), role).ok()?;
                }
                Ok(())
            }
        };
        if let Err(e) = set() {
            crate::log(&format!("ses çıkışı değiştirilemedi: {e}"));
        }
    }
}

unsafe fn id(device: &IMMDevice) -> Result<String> {
    unsafe {
        let text = device.GetId()?;
        let id = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0.cast()));
        Ok(id)
    }
}

const POLICY: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

/// Windows'un varsayılan cihazı değiştirdiği arabirim. Belgelenmemiş, ama
/// Windows 7'den beri aynı; bu iş için başka yol yok. Yalnızca sonuncusu kullanılır.
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn get_mix_format(&self) -> HRESULT;
    fn get_device_format(&self) -> HRESULT;
    fn reset_device_format(&self) -> HRESULT;
    fn set_device_format(&self) -> HRESULT;
    fn get_processing_period(&self) -> HRESULT;
    fn set_processing_period(&self) -> HRESULT;
    fn get_share_mode(&self) -> HRESULT;
    fn set_share_mode(&self) -> HRESULT;
    fn get_property_value(&self) -> HRESULT;
    fn set_property_value(&self) -> HRESULT;
    fn set_default_endpoint(&self, id: PCWSTR, role: ERole) -> HRESULT;
}

#[implement(IAudioEndpointVolumeCallback)]
struct LevelWatcher(fn());

impl IAudioEndpointVolumeCallback_Impl for LevelWatcher_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        (self.0)();
        Ok(())
    }
}

#[implement(IMMNotificationClient)]
struct DeviceWatcher(fn());

impl IMMNotificationClient_Impl for DeviceWatcher_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        (self.0)();
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDefaultDeviceChanged(&self, _: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        if role == eMultimedia {
            (self.0)();
        }
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_virtual_microphone_finds_its_program() {
        assert!(makes("SteelSeriesSonar.exe", "SteelSeries Sonar Virtual Audio Device"));
        assert!(makes("NVIDIA Broadcast.exe", "NVIDIA Broadcast"));
        assert!(!makes("Discord.exe", "SteelSeries Sonar Virtual Audio Device"));
        assert!(!makes("a.exe", "A B") && !makes("a.exe", ""));
    }

    /// Yalnızca okur: `cargo test -- --ignored who_listens`.
    #[test]
    #[ignore]
    fn who_listens_to_the_microphones() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let devices: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.unwrap();
        let list = unsafe { devices.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE) }.unwrap();
        let processes = crate::apps::processes();
        for i in 0..unsafe { list.GetCount() }.unwrap() {
            let device = unsafe { list.Item(i) }.unwrap();
            println!("MIK|{}|{}|{}|{:?}", text(&device, &NAME), text(&device, &CARD), is_virtual(&device), listeners(&device, &processes));
        }
        println!("KAYNAK|{:?}", Audio::start(|| (), || ()).sources().map(|s| s.len()));
    }
}
