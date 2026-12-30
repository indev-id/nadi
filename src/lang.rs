//! The languages of status pages and of the mail to their subscribers. The English text is the key, so a page reads
//! naturally in the code, and a test makes sure that every text has a translation.

use crate::notify::Alert;
use crate::util::{fmt_date, fmt_duration, fmt_time};
use chrono::Datelike;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lang {
    En,
    Id,
}

impl Lang {
    pub fn parse(code: &str) -> Option<Lang> {
        match code {
            "en" => Some(Lang::En),
            "id" => Some(Lang::Id),
            _ => None,
        }
    }

    /// The language of a page, or of the whole site when the page leaves it open.
    pub fn of(page: &str, site: &str) -> Lang {
        Lang::parse(page).or(Lang::parse(site)).unwrap_or(Lang::En)
    }

    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Id => "id",
        }
    }

    pub fn t(self, en: &'static str) -> &'static str {
        self.known(en).unwrap_or(en)
    }

    /// The same with a value for each {}.
    pub fn f(self, en: &'static str, values: &[&str]) -> String {
        let mut parts = self.t(en).split("{}");
        let mut out = parts.next().unwrap_or_default().to_string();
        for (i, part) in parts.enumerate() {
            out.push_str(values.get(i).copied().unwrap_or_default());
            out.push_str(part);
        }
        out
    }

    /// For text from the database: translated when nadi wrote it, None when a person did.
    pub fn known(self, text: &str) -> Option<&'static str> {
        match self {
            Lang::En => None,
            Lang::Id => ID.iter().find(|(en, _)| *en == text).map(|(_, id)| *id),
        }
    }

    /// "In 2 days": rounded, for something that is still to come.
    pub fn until(self, ms: i64) -> String {
        let n = |unit: i64| (ms + unit / 2) / unit;
        let (days, hours) = (n(86_400_000), n(3_600_000));
        match () {
            _ if hours >= 36 => self.f("In {} days", &[&days.to_string()]),
            _ if hours >= 24 => self.t("In 1 day").into(),
            _ if hours > 1 => self.f("In {} hours", &[&hours.to_string()]),
            _ if ms >= 45 * 60_000 => self.t("In 1 hour").into(),
            _ => self.f("In {} minutes", &[&n(60_000).max(2).to_string()]),
        }
    }

    pub fn percent(self, v: f64) -> String {
        // Only a perfect record is 100.
        let v = if v < 100.0 { v.min(99.99) } else { v };
        let s = format!("{v:.2}%");
        if self == Lang::Id { s.replace('.', ",") } else { s }
    }

    pub fn date(self, ts: i64) -> String {
        match (self, chrono::DateTime::from_timestamp_millis(ts)) {
            (Lang::Id, Some(d)) => format!("{} {} {}", d.day(), MONTHS_ID[d.month0() as usize], d.year()),
            _ => fmt_date(ts),
        }
    }

    /// "December 2026"
    pub fn month(self, ts: i64) -> String {
        match (self, chrono::DateTime::from_timestamp_millis(ts)) {
            (Lang::Id, Some(d)) => format!("{} {}", FULL_MONTHS_ID[d.month0() as usize], d.year()),
            (_, Some(d)) => d.format("%B %Y").to_string(),
            _ => String::new(),
        }
    }

    pub fn time(self, ts: i64) -> String {
        match (self, chrono::DateTime::from_timestamp_millis(ts)) {
            (Lang::Id, Some(d)) => format!("{}, {} UTC", self.date(ts), d.format("%H.%M")),
            _ => fmt_time(ts),
        }
    }

    pub fn duration(self, ms: i64) -> String {
        let s = fmt_duration(ms);
        if self == Lang::En {
            return s;
        }
        let words: Vec<String> = s
            .split(' ')
            .map(|part| {
                let (n, unit) = part.split_at(part.len() - 1);
                format!("{n} {}", match unit { "d" => "hari", "h" => "jam", "m" => "menit", _ => "detik" })
            })
            .collect();
        words.join(" ")
    }
}

const MONTHS_ID: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "Mei", "Jun", "Jul", "Agu", "Sep", "Okt", "Nov", "Des"];
const FULL_MONTHS_ID: [&str; 12] = ["Januari", "Februari", "Maret", "April", "Mei", "Juni", "Juli", "Agustus", "September", "Oktober", "November", "Desember"];

/// What nadi itself writes in an alert for subscribers, in their language. Text that people wrote stays as it is.
pub fn translate(a: &Alert, lang: Lang) -> Alert {
    let mut a = a.clone();
    if lang == Lang::En {
        return a;
    }
    let text = |v: &Option<serde_json::Value>, k: &str| v.as_ref().and_then(|v| v[k].as_str()).unwrap_or_default().to_string();
    let word = |s: &str| lang.known(&crate::util::label(s)).map_or_else(|| s.to_string(), str::to_string);
    let (status, name) = (text(&a.incident, "status"), text(&a.incident, "title"));
    let maintenance = text(&a.maintenance, "title");
    let at = |k: &str| a.maintenance.as_ref().and_then(|m| m[k].as_i64()).unwrap_or_default();
    let (starts, ends) = (at("starts_at"), at("ends_at"));
    // The description follows a sentence that nadi wrote.
    let after = |sentence: String, own: String| a.message.strip_prefix(&sentence).map(|rest| format!("{own}{rest}"));
    let (title, message) = match a.event.as_str() {
        "monitor.down" => (a.title.strip_suffix(" is down").map(|n| lang.f("{} is down", &[n])), lang.known(&a.message).map(str::to_string)),
        "monitor.up" => (a.title.strip_suffix(" is back up").map(|n| lang.f("{} is back up", &[n])), lang.known(&a.message).map(str::to_string)),
        "incident.created" => {
            (Some(lang.f("Incident: {}", &[&name])), Some(lang.f("Status: {}. Severity: {}.", &[&word(&status), &word(&text(&a.incident, "severity"))])))
        }
        "incident.updated" => (Some(lang.f("Update ({}): {}", &[&word(&status), &name])), lang.known(&a.message).map(str::to_string)),
        "incident.resolved" => (Some(lang.f("Resolved: {}", &[&name])), lang.known(&a.message).map(str::to_string)),
        "maintenance.scheduled" => (
            Some(lang.f("Scheduled maintenance: {}", &[&maintenance])),
            after(format!("From {} to {}. ", fmt_time(starts), fmt_time(ends)), lang.f("From {} to {}. ", &[&lang.time(starts), &lang.time(ends)])),
        ),
        "maintenance.started" => (
            Some(lang.f("Maintenance started: {}", &[&maintenance])),
            after(format!("Expected to last until {}. ", fmt_time(ends)), lang.f("Expected to last until {}. ", &[&lang.time(ends)])),
        ),
        "maintenance.completed" => (Some(lang.f("Maintenance completed: {}", &[&maintenance])), lang.known(&a.message).map(str::to_string)),
        _ => (None, None),
    };
    if let Some(t) = title {
        a.title = t;
    }
    if let Some(m) = message {
        a.message = m;
    }
    a
}

const ID: &[(&str, &str)] = &[
    // The state of a page and its services
    ("Major outage", "Gangguan besar"),
    ("Partial outage: {} of {} services down", "Gangguan sebagian: {} dari {} layanan tidak berfungsi"),
    ("We're working on a critical incident", "Kami sedang menangani insiden kritis"),
    ("We're working on an incident", "Kami sedang menangani sebuah insiden"),
    ("Degraded performance", "Kinerja menurun"),
    ("Under maintenance", "Sedang dalam pemeliharaan"),
    ("Nothing to report yet", "Belum ada yang dilaporkan"),
    ("No recent data", "Belum ada data terbaru"),
    ("All systems operational", "Semua sistem berfungsi normal"),
    ("Operational", "Normal"),
    ("Outage", "Gangguan"),
    ("Degraded", "Menurun"),
    ("Maintenance", "Pemeliharaan"),
    ("Paused", "Dijeda"),
    ("No data", "Tidak ada data"),
    // Incidents
    ("Investigating", "Sedang diselidiki"),
    ("Identified", "Penyebab ditemukan"),
    ("Monitoring", "Sedang dipantau"),
    ("Resolved", "Selesai"),
    ("Minor", "Ringan"),
    ("Major", "Besar"),
    ("Critical", "Kritis"),
    ("Internal", "Internal"),
    ("Started {}", "Mulai {}"),
    ("Resolved {}", "Selesai {}"),
    ("Opened {}", "Dibuka {}"),
    ("Opened {}, resolved {} after {}", "Dibuka {}, selesai {} setelah {}"),
    ("Affected:", "Terdampak:"),
    ("Updates", "Perkembangan"),
    ("← Incident history", "← Riwayat insiden"),
    ("Incident history", "Riwayat insiden"),
    ("Problems of the last 12 months, and what was done about them.", "Masalah selama 12 bulan terakhir, dan apa yang sudah dilakukan."),
    ("No incidents", "Tidak ada insiden"),
    ("There were none in the last 12 months.", "Tidak ada insiden dalam 12 bulan terakhir."),
    ("{}, resolved after {}", "{}, selesai setelah {}"),
    // Maintenance
    ("Work that is running, planned or done in the last 12 months.", "Pekerjaan yang sedang berjalan, direncanakan, atau selesai dalam 12 bulan terakhir."),
    ("Running now", "Sedang berjalan"),
    ("Upcoming", "Akan datang"),
    ("Completed", "Selesai dikerjakan"),
    ("No maintenance", "Tidak ada pemeliharaan"),
    ("Nothing is planned, and there was none in the last 12 months.", "Tidak ada yang direncanakan, dan tidak ada dalam 12 bulan terakhir."),
    ("Shared incident", "Insiden yang dibagikan"),
    ("We're investigating this issue.", "Kami sedang menyelidiki masalah ini."),
    ("The issue has been identified and a fix is being worked on.", "Penyebab masalah sudah ditemukan dan perbaikannya sedang dikerjakan."),
    ("A fix has been implemented and we're monitoring the results.", "Perbaikan sudah diterapkan dan kami sedang memantau hasilnya."),
    ("This incident has been resolved.", "Insiden ini sudah selesai."),
    // The page around it
    ("{} status", "Status {}"),
    ("{} · Status", "{} · Status"),
    ("Status", "Status"),
    ("Pages", "Halaman"),
    ("Switch between light and dark", "Ganti antara terang dan gelap"),
    ("Visitors can use this on the public page.", "Pengunjung bisa memakai ini di halaman publik."),
    ("Private page. Only signed-in members can see it.", "Halaman pribadi. Hanya anggota yang sudah masuk yang bisa melihatnya."),
    ("Updated {}", "Diperbarui {}"),
    ("Planned maintenance", "Pemeliharaan terjadwal"),
    ("{} days ago", "{} hari lalu"),
    ("Today", "Hari ini"),
    ("{} uptime", "{} aktif"),
    ("Short outage", "Gangguan singkat"),
    ("Happening now", "Sedang terjadi"),
    ("Started {} ago", "Dimulai {} lalu"),
    ("{} left", "{} lagi"),
    ("{} left of {}", "{} lagi dari {}"),
    ("to", "sampai"),
    ("In {} days", "{} hari lagi"),
    ("In 1 day", "1 hari lagi"),
    ("In {} hours", "{} jam lagi"),
    ("In 1 hour", "1 jam lagi"),
    ("In {} minutes", "{} menit lagi"),
    ("Down for {}", "Terganggu selama {}"),
    ("{} of {} down", "{} dari {} terganggu"),
    ("{} of {} degraded", "{} dari {} menurun"),
    ("{} of {} in maintenance", "{} dari {} dalam pemeliharaan"),
    ("{} of {} operational", "{} dari {} normal"),
    ("All {} operational", "Semua {} normal"),
    // For search engines
    ("{} · Uptime, incidents and maintenance", "{} · Uptime, insiden, dan pemeliharaan"),
    ("See whether {} is working right now, with 90-day uptime, incident history and planned maintenance.", "Lihat apakah {} sedang berfungsi, lengkap dengan uptime 90 hari, riwayat insiden, dan pemeliharaan terjadwal."),
    ("Includes 90-day uptime, incident history and planned maintenance.", "Lengkap dengan uptime 90 hari, riwayat insiden, dan pemeliharaan terjadwal."),
    ("Incidents and outages of {} in the last 12 months: what happened, which services were affected and how long it took.", "Insiden dan gangguan {} selama 12 bulan terakhir: apa yang terjadi, layanan mana yang terdampak, dan berapa lama."),
    ("Planned, running and completed maintenance of {}, with dates and affected services.", "Pemeliharaan {} yang direncanakan, sedang berjalan, dan sudah selesai, dengan tanggal dan layanan yang terdampak."),
    ("No services here yet", "Belum ada layanan di sini"),
    ("Their status and 90-day history show up here once they are added.", "Status dan riwayat 90 harinya muncul di sini setelah ditambahkan."),
    ("Page not found", "Halaman tidak ditemukan"),
    ("This status page doesn't exist or isn't public.", "Halaman status ini tidak ada atau tidak terbuka untuk umum."),
    // A shared monitor
    ("Shared monitor", "Monitor yang dibagikan"),
    ("{} for {}", "{} selama {}"),
    ("Uptime, 24h", "Aktif, 24 jam"),
    ("7 days", "7 hari"),
    ("30 days", "30 hari"),
    ("Response", "Respons"),
    ("Response time", "Waktu respons"),
    ("Last 90 days", "90 hari terakhir"),
    ("The chart starts after two successful checks.", "Grafik dimulai setelah dua pemeriksaan berhasil."),
    // Subscribing
    ("Get notified", "Dapatkan pemberitahuan"),
    ("We'll let you know when there's an outage, an incident update or scheduled maintenance.", "Kami akan memberi tahu Anda saat ada gangguan, perkembangan insiden, atau pemeliharaan terjadwal."),
    ("Email", "Email"),
    ("Email address", "Alamat email"),
    ("Webhook", "Webhook"),
    ("Webhook URL", "URL webhook"),
    ("Subscribe", "Berlangganan"),
    ("Close", "Tutup"),
    ("Back to status page", "Kembali ke halaman status"),
    ("Check that address", "Periksa alamat itu"),
    ("Please enter a valid email address.", "Masukkan alamat email yang benar."),
    ("Check that URL", "Periksa URL itu"),
    ("Webhook URLs must be valid https:// addresses on the public internet.", "URL webhook harus berupa alamat https:// yang benar di internet publik."),
    ("Too many tries", "Terlalu banyak percobaan"),
    ("Please wait a few minutes, then try again.", "Tunggu beberapa menit, lalu coba lagi."),
    ("That webhook didn't answer", "Webhook itu tidak menjawab"),
    ("We sent it a test message and expected a 2xx answer. Check the URL, then try again later.", "Kami mengirim pesan uji dan menunggu jawaban 2xx. Periksa URL-nya, lalu coba lagi nanti."),
    ("Subscriptions are full", "Langganan sudah penuh"),
    ("This page can't take more subscribers right now.", "Halaman ini belum bisa menerima pelanggan baru saat ini."),
    ("You're subscribed", "Anda sudah berlangganan"),
    ("Your webhook will receive a JSON POST for every update on this page.", "Webhook Anda akan menerima POST JSON untuk setiap perkembangan di halaman ini."),
    ("Check your inbox", "Periksa kotak masuk Anda"),
    ("If this address isn't subscribed yet, you'll get an email with a link to confirm it.", "Jika alamat ini belum berlangganan, Anda akan menerima email dengan tautan untuk mengonfirmasinya."),
    ("Subscribed to {}", "Berlangganan {}"),
    ("This address will receive a POST for every update on the status page.", "Alamat ini akan menerima POST untuk setiap perkembangan di halaman status."),
    ("Confirm your subscription", "Konfirmasi langganan Anda"),
    ("Confirm your subscription to {}", "Konfirmasi langganan Anda ke {}"),
    ("Get an email about outages, incidents and maintenance on {}.", "Terima email tentang gangguan, insiden, dan pemeliharaan di {}."),
    ("Confirm subscription", "Konfirmasi langganan"),
    ("Subscription confirmed", "Langganan dikonfirmasi"),
    ("You'll now receive updates about outages, incidents and maintenance.", "Anda sekarang akan menerima info tentang gangguan, insiden, dan pemeliharaan."),
    ("Open the link below to start receiving status updates. If you didn't ask for this, you can ignore this email.", "Buka tautan di bawah untuk mulai menerima info status. Jika Anda tidak memintanya, abaikan saja email ini."),
    ("Unsubscribe?", "Berhenti berlangganan?"),
    ("You won't receive any more updates from {}.", "Anda tidak akan menerima info lagi dari {}."),
    ("Unsubscribe", "Berhenti berlangganan"),
    ("Unsubscribed", "Langganan dihentikan"),
    ("This address is no longer subscribed.", "Alamat ini sudah tidak berlangganan."),
    ("You won't receive any more updates from this status page.", "Anda tidak akan menerima info lagi dari halaman status ini."),
    // Mail
    ("View details", "Lihat detail"),
    ("You're receiving this because you subscribed to updates.", "Anda menerima email ini karena berlangganan info status."),
    ("Sent by nadi, open-source uptime monitoring", "Dikirim oleh nadi, pemantau uptime open source"),
    ("Status page: {}", "Halaman status: {}"),
    ("Unsubscribe: {}", "Berhenti berlangganan: {}"),
    ("{} is down", "{} mengalami gangguan"),
    ("{} is back up", "{} sudah pulih"),
    ("We noticed a problem with this service and are looking into it.", "Kami menemukan masalah pada layanan ini dan sedang memeriksanya."),
    ("This service is working again.", "Layanan ini sudah berfungsi kembali."),
    ("Incident: {}", "Insiden: {}"),
    ("Status: {}. Severity: {}.", "Status: {}. Tingkat: {}."),
    ("Update ({}): {}", "Perkembangan ({}): {}"),
    ("Resolved: {}", "Selesai: {}"),
    ("Scheduled maintenance: {}", "Pemeliharaan terjadwal: {}"),
    ("From {} to {}. ", "Dari {} sampai {}. "),
    ("Maintenance started: {}", "Pemeliharaan dimulai: {}"),
    ("Expected to last until {}. ", "Diperkirakan sampai {}. "),
    ("Maintenance completed: {}", "Pemeliharaan selesai: {}"),
    ("All affected services are back to normal monitoring.", "Semua layanan yang terdampak kembali dipantau seperti biasa."),
];

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_text_has_a_translation() {
        let mut found = 0;
        for (file, source) in [("public.rs", include_str!("public.rs")), ("lang.rs", include_str!("lang.rs")), ("mod.rs", include_str!("notify/mod.rs")), ("email.rs", include_str!("notify/email.rs"))] {
            for call in ["lang.t(\"", "lang.f(\""] {
                for rest in source.split(call).skip(1) {
                    // This very list of calls is not a text.
                    let Some((text, _)) = rest.split_once('"').filter(|(t, _)| !t.is_empty() && !t.ends_with('\\')) else { continue };
                    assert!(Lang::Id.known(text).is_some(), "{file}: no translation for {text:?}");
                    found += 1;
                }
            }
        }
        assert!(found > 60, "only {found} texts were found, so this test no longer looks in the right place");
        for (en, id) in ID {
            assert_eq!(en.matches("{}").count(), id.matches("{}").count(), "{en}");
            assert_eq!(ID.iter().filter(|(e, _)| e == en).count(), 1, "twice: {en}");
        }
    }

    #[test]
    fn numbers_and_dates() {
        let ts = 1_798_122_600_000; // 2026-12-24 14:30 UTC
        assert_eq!((Lang::Id.time(ts).as_str(), Lang::Id.date(ts).as_str()), ("24 Des 2026, 14.30 UTC", "24 Des 2026"));
        assert_eq!((Lang::Id.month(ts), Lang::En.month(ts)), ("Desember 2026".into(), "December 2026".into()));
        assert_eq!(Lang::Id.duration(3 * 3_600_000 + 4 * 60_000), "3 jam 4 menit");
        assert_eq!((Lang::Id.percent(99.998), Lang::En.percent(100.0)), ("99,99%".into(), "100.00%".into()));
        let h = 3_600_000;
        assert_eq!([48 * h - 1, 36 * h, 25 * h, 5 * h, 70 * 60_000, 10 * 60_000, 2 * 60_000].map(|ms| Lang::En.until(ms)), ["In 2 days", "In 2 days", "In 1 day", "In 5 hours", "In 1 hour", "In 10 minutes", "In 2 minutes"].map(String::from));
        assert_eq!(Lang::Id.until(48 * h), "2 hari lagi");
        assert_eq!((Lang::Id.duration(2 * 3_600_000), Lang::En.duration(48 * 3_600_000)), ("2 jam".into(), "2d".into()));
        assert_eq!((Lang::Id.percent(99.95), Lang::En.percent(99.95)), ("99,95%".into(), "99.95%".into()));
        assert_eq!(Lang::of("", "id"), Lang::Id);
        assert_eq!(Lang::of("en", "id"), Lang::En);
    }

    #[test]
    fn alerts_keep_what_people_wrote() {
        let down = translate(&Alert::new("monitor.down", "API is down", "timeout at 10.0.0.5", "critical").public(), Lang::Id);
        assert_eq!((down.title.as_str(), down.message.as_str()), ("API mengalami gangguan", "Kami menemukan masalah pada layanan ini dan sedang memeriksanya."));
        let (starts, ends) = (1_798_122_600_000, 1_798_126_200_000);
        let planned = Alert::new("maintenance.scheduled", "Scheduled maintenance: DB", format!("From {} to {}. We move to a new disk.", fmt_time(starts), fmt_time(ends)), "info")
            .maintenance(json!({ "id": 1, "title": "DB", "starts_at": starts, "ends_at": ends }));
        let a = translate(&planned.public(), Lang::Id);
        assert_eq!(a.title, "Pemeliharaan terjadwal: DB");
        assert_eq!(a.message, "Dari 24 Des 2026, 14.30 UTC sampai 24 Des 2026, 15.30 UTC. We move to a new disk.");
        let update = Alert::new("incident.updated", "Update (monitoring): Slow", "We added a server.", "warning").incident(json!({ "id": 1, "title": "Slow", "status": "monitoring", "severity": "minor" }));
        let a = translate(&update, Lang::Id);
        assert_eq!((a.title.as_str(), a.message.as_str()), ("Perkembangan (Sedang dipantau): Slow", "We added a server."));
    }
}
