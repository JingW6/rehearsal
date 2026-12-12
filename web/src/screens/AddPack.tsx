import { useRef, useState } from "react";

// Keep binary files byte-for-byte. The browser only exposes paths relative
// to the selected folder, which may have any name.
async function uploadFile(file: File) {
  const path = file.webkitRelativePath.split("/").slice(1).join("/");
  const data = await new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result).split(",")[1]);
    reader.onerror = () => reject(new Error("Could not read " + path));
    reader.readAsDataURL(file);
  });
  return { path, data };
}

export function AddPack() {
  const picker = useRef<HTMLInputElement>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");

  async function install(files: File[]) {
    if (!files.length) return;
    setBusy(true);
    setError("");
    setNotice("");
    try {
      if (!files.some((file) => file.webkitRelativePath.split("/").slice(1).join("/") === "pack.yaml")) {
        throw new Error("Choose the folder that contains pack.yaml.");
      }
      const response = await fetch("/pack/add", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ files: await Promise.all(files.map(uploadFile)) }),
      });
      const reply = await response.json();
      if (!response.ok) throw new Error(reply.error || "The pack could not be installed.");
      setNotice("Installed " + reply.pack + ".");
    } catch (e) {
      setError(e instanceof Error ? e.message : "The server did not answer.");
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="foot-row">
      <input hidden type="file" ref={picker} {...{ webkitdirectory: "" }} onChange={(event) => {
        const files = Array.from(event.currentTarget.files ?? []);
        event.currentTarget.value = "";
        void install(files);
      }} />
      <button type="button" className="btn btn-s" disabled={busy} onClick={() => picker.current?.click()}>
        {busy ? "Checking pack…" : "Add a pack"}
      </button>
      {error && <span className="intake-note" role="alert">{error}</span>}
      {notice && <span className="src" role="status">{notice}</span>}
    </div>
  );
}
