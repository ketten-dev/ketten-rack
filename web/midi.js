// KettenRack Web MIDI Controller + Akai MPK Mini MK3 OLED "KETTEN" SysEx

const MPK_RE = /mpk\s*mini/i;

export function defaultMpkMidiMappings() {
  // Akai MPK Mini MK3 default knobs K1..K8 send CC 70..77 -> top row (7 Klank + Inst Vol)
  return {
    70: 0,  // Helder
    71: 1,  // Hamer
    72: 19, // Attack
    73: 2,  // Release
    74: 20, // Filter
    75: 21, // Reso
    76: 22, // Bass
    77: 3,  // Inst Vol
  };
}

export class KettenMidiController {
  constructor(callbacks) {
    this.cb = callbacks;
    this.access = null;
    this.sysexAllowed = false;
    this.selectedInputId = "all";
    this.inputs = [];
    this.outputs = [];
    this.sysexTimer = null;
    this.sysexFallbackTimer = null;
    this.waitingMpkDump = false;
    this.pendingOledName = "KETTEN";
  }

  async connect() {
    if (!navigator.requestMIDIAccess) {
      this.cb.onStatus?.(false, false, "Web MIDI niet ondersteund (gebruik Chrome)");
      return false;
    }

    try {
      this.access = await navigator.requestMIDIAccess({ sysex: true });
      this.sysexAllowed = true;
    } catch {
      try {
        this.access = await navigator.requestMIDIAccess({ sysex: false });
        this.sysexAllowed = false;
      } catch (err) {
        this.cb.onStatus?.(false, false, `MIDI geweigerd: ${err.message || err}`);
        return false;
      }
    }

    this.access.onstatechange = () => this.refreshPorts();
    this.refreshPorts();
    return true;
  }

  refreshPorts() {
    if (!this.access) return;
    this.inputs = Array.from(this.access.inputs.values());
    this.outputs = Array.from(this.access.outputs.values());

    // Prefer Akai MPK Mini first in listings
    const sortMpk = (a, b) => (MPK_RE.test(b.name || "") ? 1 : 0) - (MPK_RE.test(a.name || "") ? 1 : 0);
    this.inputs.sort(sortMpk);
    this.outputs.sort(sortMpk);

    for (const input of this.inputs) {
      input.onmidimessage = (ev) => this.handleMessage(input, ev);
    }

    const mpk = this.findMpkInput();
    this.cb.onPorts?.(this.inputs, this.outputs, Boolean(mpk));
    if (this.inputs.length === 0) {
      this.cb.onStatus?.(true, false, "Geen MIDI keyboard");
    } else if (mpk) {
      this.cb.onStatus?.(true, true, mpk.name || "MPK Mini");
    } else {
      this.cb.onStatus?.(true, true, this.inputs[0].name || "MIDI Verbonden");
    }
  }

  setSelectedInput(id) {
    this.selectedInputId = id || "all";
  }

  findMpkInput() {
    return this.inputs.find((p) => MPK_RE.test(p.name || "")) || null;
  }

  findMpkOutput() {
    return this.outputs.find((p) => MPK_RE.test(p.name || "")) || null;
  }

  handleMessage(input, ev) {
    const data = ev.data;
    if (!data || data.length === 0) return;

    // Handle incoming Akai MPK Mini MK3 SysEx dump replies even if filtering inputs
    if (data[0] === 0xf0) {
      this.handleSysEx(input, data);
      return;
    }

    if (this.selectedInputId !== "all" && input.id !== this.selectedInputId) {
      return;
    }

    const status = data[0] & 0xf0;
    const d1 = data[1] ?? 0;
    const d2 = data[2] ?? 0;

    if (status === 0x90) {
      if (d2 > 0) {
        this.cb.onNoteOn?.(d1, d2 / 127, input.name || "");
      } else {
        this.cb.onNoteOff?.(d1);
      }
    } else if (status === 0x80) {
      this.cb.onNoteOff?.(d1);
    } else if (status === 0xb0) {
      this.cb.onCc?.(d1, d2 / 127, d2);
    } else if (status === 0xe0) {
      const bend14 = (d2 << 7) | d1;
      const centered = (bend14 - 8192) / 8192;
      this.cb.onPitchBend?.(centered);
    }
  }

  handleSysEx(_input, data) {
    // Akai MPK Mini MK3 Program Data dump: F0 47 [00|7F] 49 67 ...
    if (
      this.waitingMpkDump &&
      data.length >= 24 &&
      data[1] === 0x47 &&
      data[3] === 0x49 &&
      data[4] === 0x67
    ) {
      this.waitingMpkDump = false;
      clearTimeout(this.sysexTimer);
      clearTimeout(this.sysexFallbackTimer);

      const out = this.findMpkOutput();
      if (!out) {
        this.cb.onOledNotice?.("MPK OLED", "Geen uitgangspoort");
        return;
      }

      // Clone dump, switch command byte 0x67 -> 0x64 (write), target RAM slot (byte 7 = 0x00, non-destructive!)
      const patched = new Uint8Array(data);
      patched[4] = 0x64;
      if (patched.length > 7) patched[7] = 0x00;

      // Write ASCII program name (e.g. "KETTEN") into bytes 8..24 padded with 0x00
      const label = (this.pendingOledName || "KETTEN").slice(0, 16).toUpperCase();
      for (let i = 0; i < 16 && 8 + i < patched.length - 1; i++) {
        patched[8 + i] = i < label.length ? label.charCodeAt(i) & 0x7f : 0x00;
      }

      try {
        out.send(patched);
        this.cb.onOledNotice?.("MPK OLED", `"${label}" verstuurd!`);
      } catch (err) {
        this.cb.onOledNotice?.("MPK OLED", `Fout: ${err.message || err}`);
      }
    }
  }

  sendKettenToMpkOled(text = "KETTEN") {
    this.pendingOledName = text;
    if (!this.access) {
      this.cb.onOledNotice?.("MPK OLED", "Eerst MIDI verbinden");
      return;
    }
    if (!this.sysexAllowed) {
      this.cb.onOledNotice?.("MPK OLED", "SysEx niet toegestaan");
      return;
    }
    const out = this.findMpkOutput();
    if (!out) {
      this.cb.onOledNotice?.("MPK OLED", "Geen MPK Mini gevonden");
      return;
    }

    this.waitingMpkDump = true;
    clearTimeout(this.sysexTimer);
    clearTimeout(this.sysexFallbackTimer);

    // Primary RAM Program read query for Akai MPK Mini MK3
    const queryPrimary = new Uint8Array([0xf0, 0x47, 0x00, 0x49, 0x66, 0x00, 0x01, 0x00, 0xf7]);
    const queryFallback = new Uint8Array([0xf0, 0x47, 0x00, 0x49, 0x66, 0x00, 0x00, 0x00, 0xf7]);

    try {
      out.send(queryPrimary);
      this.cb.onOledNotice?.("MPK OLED", "RAM uitlezen...");
    } catch (err) {
      this.waitingMpkDump = false;
      this.cb.onOledNotice?.("MPK OLED", `SysEx fout: ${err.message || err}`);
      return;
    }

    this.sysexFallbackTimer = setTimeout(() => {
      if (this.waitingMpkDump) {
        try {
          out.send(queryFallback);
        } catch {
          // ignore
        }
      }
    }, 350);

    this.sysexTimer = setTimeout(() => {
      if (this.waitingMpkDump) {
        this.waitingMpkDump = false;
        this.cb.onOledNotice?.("MPK OLED", "Geen MK3 SysEx antwoord");
      }
    }, 1100);
  }
}
