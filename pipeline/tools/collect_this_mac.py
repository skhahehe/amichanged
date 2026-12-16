#!/usr/bin/env python3
"""Record this Mac's real battery readings as a contribution to the database.

Usage:  python3 pipeline/tools/collect_this_mac.py --history original|apple|third-party|unknown

  original     the battery has never been replaced (you are the first owner, or you know its history)
  apple        replaced by Apple / an Apple Authorized Service Provider
  third-party  replaced with a non-Apple pack
  unknown      you don't know (still useful: design capacity, gauge IC and formats are real)

Writes pipeline/contrib/<hw_model>_<id>.json. Privacy: the battery serial is reduced to its first
3 characters (the OEM prefix) plus a one-way hash used only to drop duplicate submissions; the
Mac's own serial number is never read. Uses ioreg/sysctl, which ship with macOS (this is a
developer-side tool; the app itself never runs subprocesses).
"""
import argparse
import hashlib
import json
import plistlib
import subprocess
import sys
from datetime import datetime, timezone
from pathlib import Path

OUT = Path(__file__).resolve().parent.parent / "contrib"
KEEP_TOP = ["DesignCapacity", "AppleRawMaxCapacity", "MaxCapacity", "NominalChargeCapacity", "FullChargeCapacity",
            "AppleRawCurrentCapacity", "CurrentCapacity", "CycleCount", "DesignCycleCount9C", "Manufacturer",
            "DeviceName", "FirmwareSerialNumber", "ManufactureDate", "Voltage", "Temperature", "VirtualTemperature",
            "PermanentFailureStatus", "ExternalConnected", "IsCharging", "InstantAmperage", "Amperage", "BatteryPower"]
KEEP_DATA = ["DesignCapacity", "CycleCount", "CellVoltage", "Qmax", "ChemID", "ManufactureDate", "WeightedRa",
             "FccComp1", "FccComp2", "DOD0", "StateOfCharge", "Voltage"]


def sh(*cmd):
    return subprocess.run(cmd, capture_output=True, check=True).stdout


def jsonable(v):
    if isinstance(v, bytes):
        return {"hex": v.hex()}
    if isinstance(v, dict):
        return {k: jsonable(x) for k, x in v.items()}
    if isinstance(v, list):
        return [jsonable(x) for x in v]
    return v


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--history", required=True, choices=["original", "apple", "third-party", "unknown"])
    args = ap.parse_args()
    if sys.platform != "darwin":
        sys.exit("Run this on a Mac.")
    hw_model = sh("sysctl", "-n", "hw.model").decode().strip()
    entries = plistlib.loads(sh("ioreg", "-r", "-c", "AppleSmartBattery", "-a") or b"<plist><array/></plist>")
    if not entries:
        sys.exit("No AppleSmartBattery found (desktop Mac?). Nothing to record.")
    bat = entries[0]
    data = bat.get("BatteryData", {})
    serial = str(bat.get("Serial") or data.get("Serial") or "")
    record = {
        "schema": 1,
        "collected_at": datetime.now(timezone.utc).replace(microsecond=0).isoformat(),
        "hw_model": hw_model,
        "os": sh("sysctl", "-n", "kern.osproductversion").decode().strip(),
        "arch": sh("uname", "-m").decode().strip(),
        "battery_history": args.history,
        "serial_prefix": serial[:3] or None,
        "serial_len": len(serial),
        "top": {k: jsonable(bat[k]) for k in KEEP_TOP if k in bat},
        "battery_data": {k: jsonable(data[k]) for k in KEEP_DATA if k in data},
        "lifetime": jsonable({k: v for k, v in data.get("LifetimeData", {}).items() if not isinstance(v, bytes)}),
    }
    sid = hashlib.sha256(f"{hw_model}|{serial}".encode()).hexdigest()[:12]
    OUT.mkdir(exist_ok=True)
    path = OUT / f"{hw_model.replace(',', '_')}_{sid}.json"
    path.write_text(json.dumps(record, indent=1, sort_keys=True) + "\n")
    print(f"saved {path}\n  {hw_model}  design {record['top'].get('DesignCapacity')} mAh  "
          f"gauge {record['top'].get('DeviceName')}  OEM {record['top'].get('Manufacturer')}/{record['serial_prefix']}")


if __name__ == "__main__":
    main()
