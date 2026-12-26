import React, { useState } from "react";
import { Card, Row, Action, Select } from "./controls";
import { tr } from "./locale.mjs";

// A channel switch never checks the network. Keep the last choice in memory
// only, independently of the sealed application profile.
let lastChannel = "stable";
const channels = [
  ["stable", "Stable"],
  ["preview", "Preview"],
  ["offline", "Offline"],
];

function Folder({ path }) {
  return (
    <p style={{ userSelect: "all", overflowWrap: "anywhere" }}>
      %LOCALAPPDATA%\Pupue\updates\{path}
    </p>
  );
}

export function Distribution({ ui }) {
  const [channel, select] = useState(lastChannel);
  const [waiting, pending] = useState(false);
  const [result, receive] = useState(null);
  const [archive, choose] = useState("");
  const copy = text[ui.lang] || text.en;
  const offline = channel === "offline";
  const busy = waiting || ui.busy;
  const change = (value) => {
    if (busy) return;
    lastChannel = value;
    select(value);
    choose("");
    receive(null);
  };

  async function perform(op) {
    if (busy) return;
    if (window.preview) {
      receive({ status: "demo" });
      return;
    }
    const request = { channel, op };
    pending(true);
    try {
      if (op !== "check") {
        const rollback = op === "rollback";
        const version = rollback ? archive : result.version;
        const confirmed = await ui.confirm({
          title: (rollback ? copy.rollback : copy.prepare) + " · " + version,
          body: copy.confirm,
          buttons: [
            [tr("Отмена"), false],
            [copy.prepare, true],
          ],
        });
        if (!confirmed) return;
        request.confirmed = true;
        request.version = version;
        if (!rollback) request.token = result.token;
      }
      receive(null);
      const data = await ui.call("distribution", request);
      receive(data);
      choose(data.archives?.[0] || "");
    } catch (e) {
      ui.error(e);
    } finally {
      pending(false);
    }
  }
  return (
    <Card title={copy.updates + " · Silune " + ui.data.version}>
      <Row title={copy.channel}>
        <Select
          id="distribution-channel"
          name={copy.channel}
          options={channels}
          value={channel}
          change={change}
        />
        <Action disabled={busy} onClick={() => perform("check")}>
          {waiting
            ? tr("Проверка…")
            : tr(offline ? "Проверить" : "Проверить обновления")}
        </Action>
      </Row>
      <p>{offline ? copy.local : copy.internet}</p>
      {offline && <Folder path="incoming" />}
      <div role="status" aria-live="polite">
        {result && (
          <p>
            {copy[result.status] || copy.invalid}
            {result.version && <strong> · {result.version}</strong>}
          </p>
        )}
        {result?.status === "ready" && (
          <>
            <Folder
              path={
                (result.rollback ? "rollback" : "ready") + "\\" + result.version
              }
            />
            <p>
              {copy.prepared} {result.msi && !result.rollback && copy.install}
            </p>
          </>
        )}
      </div>
      {offline && result?.status === "verified" && (
        <div className="actions">
          <Action disabled={busy} primary onClick={() => perform("stage")}>
            {copy.prepare}
          </Action>
        </div>
      )}
      {offline && result?.archives?.length > 0 && (
        <Row title={copy.rollback}>
          <Select
            id="distribution-rollback"
            name={copy.rollback}
            options={result.archives.map((v) => [v, v])}
            value={archive}
            change={(v) => {
              if (!busy) choose(v);
            }}
          />
          <Action disabled={busy} onClick={() => perform("rollback")}>
            {copy.prepare}
          </Action>
        </Row>
      )}
    </Card>
  );
}

const text = {
  en: {
    updates: "Updates",
    channel: "Channel",
    internet: "One GitHub request when you check. No automatic download.",
    local: "Put the extracted signed release files here, then check offline.",
    newer: "Newer version",
    current: "No newer version found",
    none: "No preview among the last 20 releases.",
    network: "Cannot reach GitHub or read the release. Retry later.",
    missing: "No release manifest found in the incoming folder.",
    invalid: "Verification failed. Check the signature and package files.",
    verified: "Release verified",
    old: "This package is the same version or older.",
    changed: "The package changed. Check again.",
    exists: "The destination exists. Nothing was replaced.",
    storage: "Cannot write files. Check folder permissions and free space.",
    prepare: "Prepare a copy",
    confirm:
      "Make a separate verified copy? The current installation and profile will stay unchanged. No program will run.",
    rollback: "Local rollback",
    ready: "Verified copy ready",
    install: "Close Silune before manually running the verified MSI.",
    prepared: "Nothing has been installed or launched.",
    demo: "Open the desktop app to use this feature.",
  },
  ru: {
    updates: "Обновления",
    channel: "Канал",
    internet:
      "При проверке выполняется один запрос к GitHub. Автозагрузки нет.",
    local:
      "Поместите распакованные файлы подписанной поставки в эту папку и запустите проверку без сети.",
    newer: "Доступна более новая версия",
    current: "Более новых версий нет",
    none: "Среди последних 20 релизов нет предварительной версии.",
    network: "Не удалось получить данные с GitHub. Повторите позже.",
    missing: "Во входной папке нет манифеста поставки.",
    invalid: "Проверка не пройдена. Проверьте подпись и комплект файлов.",
    verified: "Поставка проверена",
    old: "Эта версия уже установлена или старше текущей.",
    changed: "Поставка изменилась. Проверьте заново.",
    exists: "Папка уже есть. Файлы сохранены без изменений.",
    storage:
      "Не удалось записать файлы. Проверьте права на папку и место на диске.",
    prepare: "Подготовить копию",
    confirm:
      "Подготовить проверенную копию отдельно? Установка и профиль останутся без изменений. Программы не будут запускаться.",
    rollback: "Локальный откат",
    ready: "Проверенная копия готова",
    install: "Закройте Silune перед ручным запуском проверенного MSI.",
    prepared: "Установка и запуск не выполнялись.",
    demo: "Откройте приложение Silune для этой операции.",
  },
  de: {
    updates: "Updates",
    channel: "Kanal",
    internet: "Eine Anfrage an GitHub pro Suche. Kein automatischer Download.",
    local:
      "Entpackte Dateien des signierten Releases hier ablegen und offline prüfen.",
    newer: "Neuere Version verfügbar",
    current: "Keine neuere Version gefunden",
    none: "Keine Vorschau unter den letzten 20 Releases.",
    network: "GitHub-Daten nicht abrufbar. Später erneut versuchen.",
    missing: "Im Eingangsordner fehlt das Release-Manifest.",
    invalid: "Prüfung fehlgeschlagen. Signatur und Paketdateien prüfen.",
    verified: "Release geprüft",
    old: "Dieses Paket ist gleich alt oder älter.",
    changed: "Das Paket hat sich geändert. Erneut prüfen.",
    exists: "Der Zielordner existiert bereits. Es wurde nichts ersetzt.",
    storage:
      "Schreiben fehlgeschlagen. Berechtigungen und freien Speicher prüfen.",
    prepare: "Kopie vorbereiten",
    confirm:
      "Separate geprüfte Kopie erstellen? Installation und Profil bleiben unverändert. Kein Programm wird gestartet.",
    rollback: "Lokale Wiederherstellung",
    ready: "Geprüfte Kopie bereit",
    install:
      "Silune schließen, bevor die geprüfte MSI-Datei manuell gestartet wird.",
    prepared: "Es wurde nichts installiert oder gestartet.",
    demo: "Dafür ist die Desktop-App erforderlich.",
  },
  es: {
    updates: "Actualizaciones",
    channel: "Canal",
    internet:
      "Se consulta GitHub una vez por comprobación. Sin descargas automáticas.",
    local:
      "Coloca aquí los archivos extraídos de la versión firmada y compruébalos sin conexión.",
    newer: "Hay una versión más reciente",
    current: "No se encontró una versión más reciente",
    none: "No hay versiones preliminares entre las últimas 20 publicaciones.",
    network:
      "No se pudieron leer los datos de GitHub. Vuelve a intentarlo más tarde.",
    missing: "Falta el manifiesto en la carpeta de entrada.",
    invalid:
      "Error de verificación. Comprueba la firma y los archivos del paquete.",
    verified: "Versión verificada",
    old: "El paquete es de la misma versión o de una anterior.",
    changed: "El paquete ha cambiado. Vuelve a comprobarlo.",
    exists: "La carpeta de destino ya existe. No se ha reemplazado nada.",
    storage:
      "No se pudo escribir. Comprueba los permisos y el espacio disponible.",
    prepare: "Preparar copia",
    confirm:
      "¿Crear una copia verificada aparte? La instalación y el perfil no cambiarán. No se ejecutará ningún programa.",
    rollback: "Recuperación local",
    ready: "Copia verificada lista",
    install: "Cierra Silune antes de ejecutar manualmente el MSI verificado.",
    prepared: "No se ha instalado ni ejecutado nada.",
    demo: "Abre la aplicación de escritorio para continuar.",
  },
  fr: {
    updates: "Mises à jour",
    channel: "Canal",
    internet:
      "Une requête à GitHub par vérification. Aucun téléchargement automatique.",
    local:
      "Placez ici les fichiers extraits de la version signée, puis vérifiez-les hors ligne.",
    newer: "Nouvelle version disponible",
    current: "Aucune version plus récente",
    none: "Aucune préversion parmi les 20 dernières publications.",
    network: "Impossible de lire les données de GitHub. Réessayez plus tard.",
    missing: "Manifeste absent du dossier d’entrée.",
    invalid:
      "Échec de la vérification. Vérifiez la signature et les fichiers du paquet.",
    verified: "Version vérifiée",
    old: "Ce paquet est de la même version ou d’une version antérieure.",
    changed: "Le paquet a changé. Vérifiez-le à nouveau.",
    exists: "Le dossier cible existe déjà. Aucun fichier remplacé.",
    storage:
      "Écriture impossible. Vérifiez les autorisations et l’espace disponible.",
    prepare: "Préparer une copie",
    confirm:
      "Créer une copie vérifiée à part ? L’installation et le profil resteront inchangés. Aucun programme ne sera lancé.",
    rollback: "Restauration locale",
    ready: "Copie vérifiée prête",
    install: "Fermez Silune avant de lancer manuellement le MSI vérifié.",
    prepared: "Aucune installation ni exécution.",
    demo: "Ouvrez l’application de bureau pour continuer.",
  },
  pt: {
    updates: "Atualizações",
    channel: "Canal",
    internet:
      "Uma consulta ao GitHub por verificação. Sem downloads automáticos.",
    local:
      "Coloque aqui os arquivos extraídos da versão assinada e verifique offline.",
    newer: "Há uma versão mais recente",
    current: "Nenhuma versão mais recente encontrada",
    none: "Nenhuma prévia nas últimas 20 versões.",
    network: "Não foi possível ler os dados do GitHub. Tente mais tarde.",
    missing: "Manifesto ausente na pasta de entrada.",
    invalid:
      "Falha na verificação. Confira a assinatura e os arquivos do pacote.",
    verified: "Versão verificada",
    old: "O pacote é da mesma versão ou de uma versão anterior.",
    changed: "O pacote mudou. Verifique de novo.",
    exists: "A pasta de destino já existe. Nenhum arquivo foi substituído.",
    storage: "Falha ao gravar. Verifique as permissões e o espaço livre.",
    prepare: "Preparar cópia",
    confirm:
      "Criar uma cópia verificada em outra pasta? A instalação e o perfil serão mantidos. Nenhum programa será executado.",
    rollback: "Restauração local",
    ready: "Cópia verificada pronta",
    install: "Feche o Silune antes de executar manualmente o MSI verificado.",
    prepared: "Nada foi instalado ou executado.",
    demo: "Abra o aplicativo para usar este recurso.",
  },
  tr: {
    updates: "Güncellemeler",
    channel: "Kanal",
    internet:
      "Her kontrolde GitHub’a bir istek gönderilir. Otomatik indirme yapılmaz.",
    local:
      "İmzalı sürümün dosyalarını buraya çıkarın ve çevrimdışı kontrol edin.",
    newer: "Daha yeni sürüm var",
    current: "Daha yeni sürüm bulunamadı",
    none: "Son 20 sürüm arasında önizleme yok.",
    network: "GitHub verileri alınamadı. Daha sonra tekrar deneyin.",
    missing: "Giriş klasöründe sürüm bildirimi yok.",
    invalid: "Doğrulama başarısız. İmzayı ve paket dosyalarını kontrol edin.",
    verified: "Sürüm doğrulandı",
    old: "Paket sürümü aynı veya daha eski.",
    changed: "Paket değişti. Tekrar kontrol edin.",
    exists: "Hedef klasör zaten var. Hiçbir dosya değiştirilmedi.",
    storage: "Yazılamadı. İzinleri ve boş alanı kontrol edin.",
    prepare: "Kopya hazırla",
    confirm:
      "Ayrı bir doğrulanmış kopya oluşturulsun mu? Kurulum ve profil değişmeyecek. Hiçbir program çalıştırılmayacak.",
    rollback: "Yerel geri yükleme",
    ready: "Doğrulanmış kopya hazır",
    install:
      "Doğrulanan MSI dosyasını elle çalıştırmadan önce Silune’u kapatın.",
    prepared: "Hiçbir şey yüklenmedi veya çalıştırılmadı.",
    demo: "Bu özellik için masaüstü uygulamasını açın.",
  },
  zh: {
    updates: "更新",
    channel: "渠道",
    internet: "每次检查向 GitHub 发送一次请求，不会自动下载。",
    local: "将已签名版本的文件解压到此处，然后离线检查。",
    newer: "有更新版本",
    current: "未找到更新版本",
    none: "最近 20 个版本中没有预览版。",
    network: "无法读取 GitHub 数据。请稍后重试。",
    missing: "传入文件夹中没有版本清单。",
    invalid: "验证失败。请检查签名和软件包文件。",
    verified: "版本已验证",
    old: "该版本与当前版本相同或更早。",
    changed: "软件包已更改，请重新检查。",
    exists: "目标文件夹已存在，未替换任何文件。",
    storage: "写入失败。请检查文件夹权限和可用空间。",
    prepare: "准备副本",
    confirm:
      "是否单独创建已验证的副本？当前安装和配置将保持不变，也不会运行任何程序。",
    rollback: "本地回退",
    ready: "已验证的副本已就绪",
    install: "手动运行已验证的 MSI 前，请先关闭 Silune。",
    prepared: "未安装或运行任何程序。",
    demo: "请打开桌面应用以使用此功能。",
  },
  ja: {
    updates: "アップデート",
    channel: "チャンネル",
    internet:
      "確認時に GitHub へ 1 回だけ問い合わせます。自動ダウンロードは行いません。",
    local: "署名済みリリースのファイルをここに展開し、オフラインで確認します。",
    newer: "新しいバージョンがあります",
    current: "新しいバージョンはありません",
    none: "直近 20 件のリリースにプレビュー版はありません。",
    network: "GitHub のデータを取得できません。後でお試しください。",
    missing: "受け取りフォルダーにリリースのマニフェストがありません。",
    invalid: "検証できません。署名とパッケージのファイルを確認してください。",
    verified: "リリースを検証しました",
    old: "現在と同じか古いバージョンです。",
    changed: "パッケージが変更されました。もう一度確認してください。",
    exists: "保存先が既に存在します。ファイルは置き換えていません。",
    storage: "書き込めません。アクセス権と空き容量を確認してください。",
    prepare: "コピーを準備",
    confirm:
      "検証済みのコピーを別に作成しますか？現在のインストールとプロファイルは変更されず、プログラムも起動しません。",
    rollback: "ローカルで復元",
    ready: "検証済みのコピーを準備しました",
    install: "検証済みの MSI を手動で実行する前に Silune を閉じてください。",
    prepared: "インストールや実行は行っていません。",
    demo: "デスクトップアプリを開いてください。",
  },
  ko: {
    updates: "업데이트",
    channel: "채널",
    internet:
      "확인할 때마다 GitHub에 한 번만 요청합니다. 자동으로 다운로드하지 않습니다.",
    local: "서명된 릴리스 파일의 압축을 여기에 풀고 오프라인으로 확인하세요.",
    newer: "새 버전이 있습니다",
    current: "더 최신 버전이 없습니다",
    none: "최근 릴리스 20개에 미리 보기 버전이 없습니다.",
    network: "GitHub 정보를 가져오지 못했습니다. 나중에 다시 시도하세요.",
    missing: "수신 폴더에 릴리스 매니페스트가 없습니다.",
    invalid: "검증 실패. 서명과 패키지 파일을 확인하세요.",
    verified: "릴리스 검증 완료",
    old: "현재와 같거나 이전 버전입니다.",
    changed: "패키지가 변경되었습니다. 다시 확인하세요.",
    exists: "대상 폴더가 이미 있습니다. 파일을 교체하지 않았습니다.",
    storage: "파일을 쓸 수 없습니다. 폴더 권한과 여유 공간을 확인하세요.",
    prepare: "복사본 준비",
    confirm:
      "검증된 복사본을 별도로 만들까요? 기존 설치 및 프로필은 유지되며 프로그램은 실행되지 않습니다.",
    rollback: "로컬 복원",
    ready: "검증된 복사본 준비 완료",
    install: "검증된 MSI를 수동으로 실행하기 전에 Silune을 닫으세요.",
    prepared: "설치하거나 실행한 항목이 없습니다.",
    demo: "데스크톱 앱을 열어 사용하세요.",
  },
};
