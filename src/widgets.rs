//! Bara ve ada paneline konabilecek her şeyin tablosu. Yeni bir widget önce
//! buraya yazılır; içeriğini `tiles` doldurur, görünüşünü `widgets.slint` çizer.

use serde::{Deserialize, Serialize};

use crate::lang::tr;
use crate::{CardKind, WidgetStyle};

pub struct Info {
    pub style: WidgetStyle,
    pub group: usize,
    /// Renk tonu, derece. Eksi değer renksiz demektir.
    pub hue: f32,
    /// Tıklayınca açılan kart. Kendi işi olan widget'larda sağ tık menüsünden açılır.
    pub card: Option<Card>,
    pub glyph: &'static str,
    pub title: &'static str,
    /// Listede ve etikette çıkan kısa açıklama.
    pub hint: &'static str,
}

pub struct CardInfo {
    pub kind: CardKind,
    pub glyph: &'static str,
    pub hue: f32,
    /// Panelde kapladığı sütun.
    pub span: usize,
    pub title: &'static str,
}

pub const GROUPS: [&str; 10] = ["Temel", "Saatler", "Hava durumu", "Üretkenlik", "Sistem", "Finans", "Haber", "Uygulama ve dosya", "Ses ve ekran", "Araçlar"];

macro_rules! kinds {
    ($($(#[$extra:meta])* $kind:ident $style:ident $group:literal $hue:literal ($($card:ident)?) $glyph:tt $title:literal $hint:literal;)*) => {
        /// Dosyadaki adı, küçük harfle yazılmış halidir.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(rename_all = "lowercase")]
        pub enum Kind { $($(#[$extra])* $kind,)* }

        impl Kind {
            /// Arayüzdeki sıra numarası bu dizideki yerdir.
            pub const ALL: &'static [Kind] = &[$(Kind::$kind,)*];

            pub fn info(self) -> Info {
                match self {
                    $(Kind::$kind => Info {
                        style: WidgetStyle::$style, group: $group, hue: $hue as f32, card: None$(.or(Some(Card::$card)))?,
                        glyph: $glyph, title: tr($title), hint: tr($hint),
                    },)*
                }
            }
        }
    };
}

impl Kind {
    /// Genişliği seçilebilen widget'ın en dar ve en geniş hali, mantıksal piksel.
    pub fn widths(self) -> Option<(u32, u32)> {
        Some(match self.info().style {
            WidgetStyle::Apps => (42, 1600),
            WidgetStyle::Island => (64, 700),
            WidgetStyle::Space => (8, 400),
            WidgetStyle::Hours => (72, 280),
            WidgetStyle::Graph => (52, 200),
            WidgetStyle::Bars => (56, 240),
            // Simgesi olmayan yazılar.
            WidgetStyle::Tile if self.is_plain() => (48, 400),
            WidgetStyle::Tile | WidgetStyle::Ring | WidgetStyle::Weather | WidgetStyle::Moon => (40, 400),
            WidgetStyle::Agenda => (40, 400),
            WidgetStyle::Quote | WidgetStyle::Music | WidgetStyle::Battery => (44, 400),
            _ => return None,
        })
    }

    /// Çiziminde kendi rengini kullanıyor mu? Ötekilerde renk seçmek bir şey değiştirmez.
    pub fn has_color(self) -> bool {
        use WidgetStyle::*;
        !matches!(self.info().style, Search | Apps | Side | Space | Separator | Tray | Moon | Weather | Hours | Music | Sunny)
    }

    /// Başka widget'ların yanında duran uygulamaların grupları.
    pub const SIDES: [Kind; 3] = [Kind::Side, Kind::Side2, Kind::Side3];

    /// Kaçıncı yan grup, birden başlar; değilse 0.
    pub fn side(self) -> usize {
        Self::SIDES.iter().position(|k| *k == self).map_or(0, |at| at + 1)
    }

    /// Yalnızca yazıdan oluşan, simgeye indirilemeyen widget'lar.
    pub fn is_plain(self) -> bool {
        use Kind::*;
        matches!(self, Clock | Seconds | Words | World | Utc | Week | Greeting | Bitcoin | Ethereum | Dollar | Euro | Sterling | Gold | Bist | Stock)
    }
}

macro_rules! cards {
    ($($(#[$extra:meta])* $card:ident $glyph:tt $hue:literal $span:literal $title:literal;)*) => {
        /// Ada panelinin kartları. Çoğu, bardaki bir widget'a tıklayınca tek başına da açılır.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "lowercase")]
        pub enum Card { $($(#[$extra])* $card,)* }

        impl Card {
            pub const ALL: &'static [Card] = &[$(Card::$card,)*];

            pub fn info(self) -> CardInfo {
                match self {
                    $(Card::$card => CardInfo {
                        kind: CardKind::$card, glyph: $glyph, hue: $hue as f32, span: $span, title: tr($title),
                    },)*
                }
            }
        }
    };
}

kinds! {
    Apps Apps 0 -1 (Favorites) "\u{E737}" "Açık pencereler" "Açık pencerelerin simgeleri.";
    Island Island 0 -1 () "\u{E8D6}" "Dinamik ada" "Saat, müzik ve sayaç. Tıklayınca panel açılır.";
    Start Start 0 255 () "\u{E71D}" "Başlat" "Uygulama aramasını açar.";
    SearchBox Search 0 -1 () "\u{E721}" "Arama kutusu" "Uygulama, dosya ve ayar arar.";
    QuickPanel Quick 0 255 () "\u{E9E9}" "Hızlı panel" "Ağ, Bluetooth, ses ve parlaklık. Tekerlekle sesi değiştirir.";
    Tray Tray 0 -1 () "\u{E70E}" "Tepsi" "Arka planda çalışan uygulamalar.";
    Edit Button 0 -1 () "\u{E70F}" "Düzenle" "Barı düzenlemeyi açar.";
    Separator Separator 0 -1 () "\u{E784}" "Ayraç" "İki widget'ın arasına ince çizgi.";
    Separator2 Separator 0 -1 () "\u{E784}" "Ayraç 2" "İki widget'ın arasına ince çizgi.";
    Separator3 Separator 0 -1 () "\u{E784}" "Ayraç 3" "İki widget'ın arasına ince çizgi.";
    Space Space 0 -1 () "\u{E76F}" "Boşluk" "İki widget'ın arasına boş yer.";
    Side Side 0 -1 () "\u{E737}" "Yan uygulamalar" "Buraya sürüklediğin uygulamalar.";
    Side2 Side 0 -1 () "\u{E737}" "Yan uygulamalar 2" "Buraya sürüklediğin uygulamalar.";
    Side3 Side 0 -1 () "\u{E737}" "Yan uygulamalar 3" "Buraya sürüklediğin uygulamalar.";
    Space2 Space 0 -1 () "\u{E76F}" "Boşluk 2" "İki widget'ın arasına boş yer.";

    Clock Tile 1 265 (Clock) "\u{E823}" "Saat ve tarih" "Saat ve tarih.";
    Seconds Tile 1 250 (Clock) "\u{E916}" "Saniyeli saat" "Saniyesiyle birlikte saat.";
    Analog Analog 1 235 (Clock) "\u{E823}" "Akrepli saat" "Küçük akrepli saat.";
    Flip Flip 1 30 (Clock) "\u{E823}" "Yaprak saat" "Eski garların çevrilen yapraklı saati.";
    Words Tile 1 310 (Clock) "\u{E8D2}" "Yazıyla saat" "Saati okunuşuyla yazar.";
    Binary Binary 1 150 (Clock) "\u{E81E}" "İkili saat" "Saat ve dakika rakam yerine ışıklarla.";
    World Tile 1 200 (World) "\u{E774}" "Dünya saati" "Başka şehirde saat. Tekerlekle şehir değiştir, tıkla hepsini gör.";
    Utc Tile 1 215 (World) "\u{E909}" "UTC" "Dünya ortak saati.";
    Date Date 1 340 (Calendar) "\u{E787}" "Takvim yaprağı" "Bugünün günü ve sayısı.";
    Week Tile 1 325 (Calendar) "\u{E8BF}" "Hafta numarası" "Yılın kaçıncı haftası.";
    Day Ring 1 90 (Sun) "\u{E706}" "Günün ilerleyişi" "Günün yüzde kaçı geçti.";
    Year Ring 1 130 (Year) "\u{E81C}" "Yılın ilerleyişi" "Yılın yüzde kaçı geçti.";
    NewYear Tile 1 15 (Year) "\u{E7C1}" "Yılbaşına kalan" "Yılbaşına kaç gün kaldı.";
    Moon Moon 1 280 (Moon) "\u{E708}" "Ay evresi" "Ayın bu geceki hali.";
    Stopwatch Tile 1 45 (Stopwatch) "\u{E916}" "Kronometre" "Tıkla aç, orta tuşla başlat veya durdur.";
    Alarm Tile 1 25 (Alarm) "\u{EA8F}" "Alarm" "Tıkla saatini ayarla, orta tuşla kur veya kapat.";
    WorkEnd Tile 1 70 (Workend) "\u{E821}" "Mesai bitimi" "Mesainin bitmesine kalan süre. Tıkla saatini ayarla.";

    Weather Weather 2 235 (Hourly) "\u{E753}" "Hava durumu" "Şu anki sıcaklık ve saatlik tahmin.";
    Tomorrow Weather 2 250 (Weather) "\u{E753}" "Yarının havası" "Yarının en yüksek ve en düşük sıcaklığı.";
    Hourly Hours 2 225 (Hourly) "\u{E9CA}" "Saatlik hava" "Sıradaki dört saatin havası.";
    Rain Ring 2 260 (Hourly) "\u{EB42}" "Yağış ihtimali" "Önümüzdeki saatlerde en yüksek yağış ihtimali.";
    Wind Tile 2 185 (Hourly) "\u{EBE6}" "Rüzgar" "Rüzgarın hızı ve yönü.";
    Humidity Ring 2 215 (Hourly) "\u{EB42}" "Nem" "Havadaki nem oranı.";
    Uv Tile 2 95 (Sun) "\u{E706}" "UV endeksi" "Bugünün en yüksek UV değeri.";
    Sun Tile 2 60 (Sun) "\u{ED39}" "Gün doğumu ve batımı" "Sıradaki gün doğumu veya batımı.";
    Air Tile 2 155 (Air) "\u{E9CA}" "Hava kalitesi" "Avrupa hava kalitesi endeksi. Küçük değer iyidir.";

    Agenda Agenda 3 12 (Agenda) "\u{E787}" "Ajanda" "Takvim ve yapılacaklar bir arada: sıradaki iş ve günün çizelgesi.";
    Todo Tile 3 85 (Todos) "\u{E73A}" "Sıradaki iş" "Yapılacaklar listesinin ilk maddesi.";
    TodoCount Ring 3 75 (Todos) "\u{E9D5}" "İşlerin ilerleyişi" "Yapılacakların kaçı bitti.";
    Today Tile 3 60 (Todos) "\u{E8BF}" "Bugünün işleri" "Bugüne yazdığın işlerin sayısı.";
    Deadline Tile 3 20 (Todos) "\u{E823}" "Yaklaşan gün" "Tarihli işlerin en yakını ve kalan gün.";
    Timer Ring 3 35 (Timer) "\u{E916}" "Zamanlayıcı" "Tıkla süreyi ayarla, orta tuşla başlat veya duraklat.";
    Pomodoro Ring 3 25 (Pomodoro) "\u{E7BE}" "Pomodoro" "Çalışma ve mola sayacı. Tıkla sürelerini ayarla, orta tuşla başlat.";
    Habit Ring 3 145 (Habits) "\u{E8FB}" "Alışkanlıklar" "Bugün tamamladığın alışkanlıklar.";
    Break Ring 3 165 (Break) "\u{EC32}" "Mola" "Aralıksız çalışma süren, dolunca haber verir. Tıkla süreyi ayarla.";
    ScreenTime Tile 3 295 (Break) "\u{E7F4}" "Ekran süresi" "Bugün bilgisayar başında geçen süre.";
    Copied Tile 3 190 () "\u{E8C8}" "Son kopyalanan" "Panodaki yazı. Yalnızca bellekte tutulur, tıklayınca geçmiş açılır.";
    Note Tile 3 100 (Notes) "\u{E70B}" "Not" "Not defterin. Tıkla, notların renkleriyle açılsın.";
    Water Tile 3 230 (Water) "\u{EB42}" "Su" "İçtiğin bardaklar. Orta tuşla ekle, tıkla hedefini ayarla.";
    Counter Tile 3 315 (Counter) "\u{E8EF}" "Sayaç" "Tekerlekle veya orta tuşla say, tıkla ayarla.";
    Greeting Tile 3 350 (Calendar) "\u{E76E}" "Selamlama" "Saate göre kısa bir selam.";

    Ram Ring 4 165 (System) "\u{E950}" "RAM" "Bellek kullanımı.";
    Cpu Ring 4 150 (System) "\u{E9D9}" "İşlemci" "İşlemci kullanımı.";
    Gpu Ring 4 135 (System) "\u{F211}" "Ekran kartı" "Ekran kartı kullanımı.";
    CpuGraph Graph 4 175 (System) "\u{E9D2}" "İşlemci grafiği" "İşlemci kullanımının son ölçümleri.";
    Bars Bars 4 185 (System) "\u{E9D9}" "Sistem çubukları" "İşlemci, bellek, ekran kartı ve disk bir arada.";
    TopApp Tile 4 120 (Processes) "\u{E7B8}" "En çok bellek" "En çok bellek kullanan uygulama.";
    Processes Tile 4 110 (Processes) "\u{E9F5}" "İşlem sayısı" "Çalışan işlem sayısı.";
    Disk Ring 4 200 (Disks) "\u{EDA2}" "Disk" "Windows diskinde boş yer.";
    Drives Tile 4 210 (Disks) "\u{EDA2}" "Diskler" "Bütün disklerdeki toplam boş yer.";
    Net Net 4 220 (Network) "\u{EC05}" "Ağ hızı" "Şu anki indirme ve yükleme hızı.";
    Connection Tile 4 245 (Network) "\u{E839}" "Bağlantı" "Bağlı olduğun ağın adı.";
    Ping Tile 4 140 (Network) "\u{E701}" "Gecikme" "İnternete gidiş dönüş süresi.";
    LocalIp Tile 4 230 (Network) "\u{E968}" "Yerel IP" "Bilgisayarın ağdaki adresi. Tıklayınca ayrıntılar açılır.";
    Headset Tile 4 300 (Devices) "\u{E7F6}" "Kulaklık şarjı" "Kablosuz veya Bluetooth kulaklığının şarjı.";
    Battery Battery 4 145 () "\u{E83F}" "Pil" "Pil yüzdesi.";
    Uptime Tile 4 195 (System) "\u{E7E8}" "Açık kalma süresi" "Bilgisayar ne kadar süredir açık.";

    Markets Button 5 155 (Markets) "\u{E9D2}" "Piyasalar" "Döviz, altın, kripto ve borsa bir arada.";
    Dollar Quote 5 145 (Asset) "\u{E9D2}" "Dolar" "Dolar kaç lira.";
    Euro Quote 5 260 (Asset) "\u{E9D2}" "Euro" "Euro kaç lira.";
    Sterling Quote 5 300 (Asset) "\u{E9D2}" "Sterlin" "Sterlin kaç lira.";
    Gold Quote 5 90 (Asset) "\u{E9D2}" "Gram altın" "Ons fiyatından hesaplanan gram altın.";
    Bitcoin Quote 5 65 (Asset) "\u{E9D2}" "Bitcoin" "Bitcoin kaç dolar.";
    Ethereum Quote 5 280 (Asset) "\u{E9D2}" "Ethereum" "Ethereum kaç dolar.";
    Bist Quote 5 20 (Asset) "\u{E9D2}" "BIST 100" "Borsa İstanbul endeksi.";
    Stock Quote 5 175 (Asset) "\u{E9D2}" "Hisse" "Tek bir hisse. Tekerlekle hisseyi değiştir.";
    Convert Button 5 120 (Convert) "\u{E8AB}" "Döviz çevirici" "Tutarı yaz, diğer para birimlerinde gör.";

    Headlines Tile 6 20 (News) "\u{E789}" "Gündem" "Son haberler. Tekerlekle gez, tıkla listeyi aç.";
    WorldNews Tile 6 245 (News) "\u{E774}" "Dünya haberleri" "Dünyadan son haberler.";
    Economy Tile 6 145 (News) "\u{E8C7}" "Ekonomi haberleri" "Ekonomiden son haberler.";
    Tech Tile 6 285 (News) "\u{E950}" "Bilim ve teknoloji" "Bilim ve teknolojiden son haberler.";
    Sport Tile 6 45 (News) "\u{E805}" "Spor haberleri" "Spordan son haberler.";
    Health Tile 6 175 (News) "\u{E95E}" "Sağlık haberleri" "Sağlıktan son haberler.";
    Culture Tile 6 330 (News) "\u{E8D6}" "Kültür ve sanat" "Kültür ve sanattan son haberler.";

    Favorites Button 7 270 (Favorites) "\u{E734}" "Sık açtıkların" "En çok açtığın uygulamalar.";
    RecentFile Tile 7 215 (Recent) "\u{E81C}" "Son dosya" "En son açtığın dosya.";
    LatestDownload Tile 7 150 (Recent) "\u{E896}" "Son indirilen" "En son inen dosya. Tıklayınca listesi açılır.";
    WindowCount Tile 7 240 () "\u{E737}" "Pencere sayısı" "Açık pencerelerin sayısı. Tıklayınca pencere geçişi açılır.";
    Explorer Button 7 85 () "\u{E8B7}" "Dosyalar" "Dosya Gezgini'ni açar.";
    Downloads Button 7 160 () "\u{E896}" "İndirilenler" "İndirilenler klasörünü açar.";
    Documents Button 7 230 () "\u{E8A5}" "Belgeler" "Belgeler klasörünü açar.";
    Pictures Button 7 310 () "\u{E8B9}" "Resimler" "Resimler klasörünü açar.";
    Screenshots Button 7 340 () "\u{E91B}" "Ekran görüntüleri" "Ekran görüntüleri klasörünü açar.";
    Recycle Button 7 130 () "\u{E74D}" "Çöp kutusu" "İçindeki dosya sayısı. Tıklayınca açılır, boşaltmaz.";
    Desktop Button 7 210 () "\u{E7F4}" "Masaüstü" "Bütün pencereleri indirir, bir daha tıklayınca geri getirir.";
    TaskView Button 7 255 () "\u{E7C4}" "Görev görünümü" "Windows'un görev görünümünü açar.";
    TaskManager Button 7 170 () "\u{E9D9}" "Görev Yöneticisi" "Görev Yöneticisi'ni açar.";
    FreeGame Tile 7 200 (Gifts) "\u{E7FC}" "Bedava oyun" "Epic Games'te şu an bedava olan oyun ve kalan süresi.";
    Deals Tile 7 100 (Deals) "\u{E8EC}" "Steam indirimleri" "Steam'in öne çıkan indirimleri. Tekerlekle gez, tıkla listeyi aç.";
    AppTime Tile 7 275 (Usage) "\u{E916}" "Uygulama süreleri" "Hangi uygulamada ne kadar kaldın. Bilgisayarından çıkmaz.";

    Volume Tile 8 290 () "\u{E995}" "Ses" "Tekerlekle ses ayarı, tıklayınca sessiz.";
    Mic Tile 8 10 () "\u{E720}" "Mikrofon" "Tıklayınca mikrofonu kapatır veya açar.";
    Brightness Tile 8 85 () "\u{E706}" "Parlaklık" "Tekerlekle ekran parlaklığı.";
    DarkMode Button 8 275 () "\u{E708}" "Koyu mod" "Windows'un koyu ve açık görünümü arasında geçer.";
    Music Music 8 350 (Music) "\u{E8D6}" "Çalan parça" "Çalan parçanın kapağı ve adı. Tıklayınca duraklatır.";
    Controls Controls 8 340 (Music) "\u{E768}" "Müzik düğmeleri" "Önceki, duraklat, sonraki.";

    Settings Button 9 -1 () "\u{E713}" "Ayarlar" "Windows ayarlarını açar.";
    Notifications Button 9 30 (Inbox) "\u{E91C}" "Bildirimler" "Bilgisayarın ve postanın bildirimleri tek yerde.";
    Mail Button 9 215 (Mail) "\u{E715}" "Posta" "Gelen kutun: oku, cevapla, yeni posta yaz.";
    Lock Button 9 45 () "\u{E72E}" "Kilitle" "Bilgisayarı kilitler.";
    Snip Button 9 195 () "\u{E8C6}" "Ekran alıntısı" "Seçtiğin alanın görüntüsünü alır.";
    Calculator Button 9 220 (Calculator) "\u{E8EF}" "Hesap makinesi" "Barın üstünde açılan hızlı hesap makinesi.";
    Clipboard Button 9 180 () "\u{E77F}" "Pano geçmişi" "Kopyaladıklarının listesini açar.";
    Emoji Button 9 95 () "\u{E76E}" "Emoji" "Emoji, GIF ve sembol penceresini açar.";
    Password Button 9 155 () "\u{E8D7}" "Şifre üret" "16 harfli rastgele bir şifreyi panoya koyar.";
    Dice Tile 9 15 () "\u{F158}" "Zar" "Tıklayınca zar atar.";
    Coin Tile 9 80 () "\u{E8C7}" "Yazı tura" "Tıklayınca para atar.";
    Decide Tile 9 320 () "\u{E897}" "Karar ver" "Kararsızsan tıkla: evet mi, hayır mı?";
    #[serde(alias = "fox")] Sunny Sunny 9 40 () "\u{E706}" "Güneş arkadaş" "mWT'nin güneşi barda yaşar: zıplar, göz kırpar, müzikte dans eder, gece uyur. Tıklayınca coşar.";

    Profiles Tile 9 285 (Profiles) "\u{E748}" "Profiller" "İş, oyun, okul: her birine ayrı bar. Tekerlekle geç, tıkla listeyi aç.";
    Limits Ring 9 25 (Limits) "\u{EC4A}" "Yapay zekâ limitleri" "Claude Code, Codex ve Antigravity limitlerinin ne kadarı doldu. Tekerlekle programı seç, tıkla hepsini gör.";
    Scenes Button 9 205 (Scenes) "\u{E90D}" "Pencere düzenleri" "Ders, oyun, iş: uygulamaların tek tıkla açılıp yerlerine dizilsin.";
    Shelf Tile 9 35 (Shelf) "\u{E7B8}" "Dosya rafı" "Dosyaları bara bırak, burada beklesinler. Sonra istediğin yere sürükle.";
    Snippets Button 9 135 (Snippets) "\u{E7BC}" "Hazır metinler" "Sık yazdığın metinler. Tıklayınca yazdığın yere yapışır.";
    Picker Tile 9 340 () "\u{EF3C}" "Renk seçici" "Ekrandaki bir rengin kodunu kopyalar.";
    ReadText Button 9 170 () "\u{E8D2}" "Ekrandan yazı kopyala" "Seçtiğin alandaki yazıyı okuyup panoya koyar. Görüntü bilgisayarından çıkmaz.";
}

cards! {
    Clock "\u{E823}" 265 1 "Saat";
    World "\u{E774}" 200 1 "Dünya saatleri";
    Calendar "\u{E787}" 335 1 "Takvim";
    Sun "\u{ED39}" 60 1 "Güneş";
    Moon "\u{E708}" 280 1 "Ay evresi";
    Year "\u{E81C}" 130 1 "Yıl";
    Hourly "\u{E9CA}" 235 2 "Saatlik hava";
    Weather "\u{E753}" 225 1 "Beş günlük hava";
    Air "\u{E9CA}" 155 1 "Hava kalitesi";
    Todos "\u{E73A}" 85 1 "Yapılacaklar";
    Timer "\u{E916}" 35 1 "Zamanlayıcı";
    Pomodoro "\u{E7BE}" 20 1 "Pomodoro";
    Habits "\u{E8FB}" 145 1 "Alışkanlıklar";
    Notes "\u{E70B}" 100 2 "Notlar";
    Water "\u{EB42}" 230 1 "Su";
    System "\u{E9D9}" 165 1 "Sistem";
    Processes "\u{E7B8}" 120 1 "Bellek kullananlar";
    Disks "\u{EDA2}" 200 1 "Diskler";
    Network "\u{E839}" 245 1 "Ağ";
    Devices "\u{E702}" 300 1 "Kulaklık ve cihazlar";
    Markets "\u{E9D2}" 155 1 "Piyasalar";
    Asset "\u{E9D2}" 145 2 "Grafik";
    Convert "\u{E8AB}" 120 1 "Döviz çevirici";
    News "\u{E789}" 20 2 "Haberler";
    Favorites "\u{E734}" 270 1 "Sık açtıkların";
    Recent "\u{E81C}" 215 1 "Son dosyalar";
    Music "\u{E8D6}" 350 1 "Müzik";
    Alarm "\u{EA8F}" 25 1 "Alarm";
    Workend "\u{E821}" 70 1 "Mesai bitimi";
    Break "\u{EC32}" 165 1 "Mola";
    Counter "\u{E8EF}" 315 1 "Sayaç";
    Stopwatch "\u{E916}" 45 1 "Kronometre";
    Agenda "\u{E787}" 12 2 "Ajanda";
    Profiles "\u{E748}" 285 1 "Profiller";
    Scenes "\u{E90D}" 205 2 "Pencere düzenleri";
    Shelf "\u{E7B8}" 35 1 "Dosya rafı";
    Snippets "\u{E7BC}" 135 1 "Hazır metinler";
    Gifts "\u{E7FC}" 200 1 "Bedava oyunlar";
    Deals "\u{E8EC}" 100 2 "Steam indirimleri";
    Usage "\u{E916}" 275 1 "Uygulama süreleri";
    Limits "\u{EC4A}" 25 2 "Yapay zekâ limitleri";
    Calculator "\u{E8EF}" 220 1 "Hesap makinesi";
    Inbox "\u{E91C}" 30 2 "Bildirimler";
    Mail "\u{E715}" 215 2 "Posta";
}

impl Kind {
    /// Windows'un kendi parçasını açan widget onun özgün simgesini taşır; adı
    /// kabuğun anladığı biçimde.
    pub fn program(self) -> Option<&'static str> {
        Some(match self {
            Self::Explorer => "shell:AppsFolder\\Microsoft.Windows.Explorer",
            Self::Settings => "shell:AppsFolder\\windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel",
            Self::Downloads => "shell:Downloads",
            Self::Documents => "shell:Personal",
            Self::Pictures => "shell:My Pictures",
            Self::Screenshots => "shell:Screenshots",
            Self::Recycle => "shell:RecycleBinFolder",
            Self::Desktop => "shell:Desktop",
            Self::TaskManager => "C:\\Windows\\System32\\Taskmgr.exe",
            Self::Snip => "shell:AppsFolder\\Microsoft.ScreenSketch_8wekyb3d8bbwe!App",
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_group_fits_the_palette() {
        for (group, name) in GROUPS.iter().enumerate() {
            let count = Kind::ALL.iter().filter(|k| k.info().group == group).count();
            assert!((1..=20).contains(&count), "{name}: {count}");
        }
        assert!(Kind::ALL.iter().all(|k| k.info().group < GROUPS.len()));
    }
}
