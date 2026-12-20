import { describe, expect, it } from "vitest";
import { errorText, formatSize, parseParameters, refFromHref, valueText } from "./api";
import { emptyPlan, fileName, hexSpan, isArchive } from "./batch";
import { formatBytes, isFinal, versionProblem } from "./flash";

describe("versionProblem", () => {
  it("accepts a changed version", () => {
    expect(versionProblem("bcm", "1.0", "1.1", undefined, true)).toBeNull();
  });
  it("flags an unchanged version only when a change is required", () => {
    expect(versionProblem("bcm", "1.0", "1.0", undefined, false)).toBeNull();
    expect(versionProblem("bcm", "1.0", "1.0", undefined, true)).toBe("bcm still reports 1.0");
    expect(versionProblem("bcm", null, undefined, undefined, true)).toBe("bcm still reports no version");
  });
  it("checks the expected version first", () => {
    expect(versionProblem("bcm", "1.0", "1.1", "2.0", false)).toBe("bcm reports 1.1, expected 2.0");
    expect(versionProblem("bcm", "1.0", "2.0", "2.0", true)).toBeNull();
  });
});

describe("batch helpers", () => {
  it("formats Intel HEX address spans", () => {
    expect(hexSpan({ start: 0x0800_0000, end: 0x0801_0000, dataBytes: 0, records: 0 })).toBe(
      "0x08000000–0x0800FFFF",
    );
    expect(hexSpan({ start: 0, end: 0, dataBytes: 0, records: 0 })).toBe("0x00000000–0x00000000");
  });
  it("recognises archives and file names", () => {
    expect(isArchive("fw/BCM.tar.gz")).toBe(true);
    expect(isArchive("fw.TGZ")).toBe(true);
    expect(isArchive("fw.zip")).toBe(false);
    expect(fileName("C:\\fw\\a.hex")).toBe("a.hex");
    expect(fileName("/tmp/b.hex")).toBe("b.hex");
    expect(emptyPlan().steps).toEqual([]);
  });
});

describe("flash helpers", () => {
  it("knows final stages", () => {
    expect(isFinal("completed")).toBe(true);
    expect(isFinal("cancelled")).toBe(true);
    expect(isFinal("executing")).toBe(false);
  });
  it("formats sizes", () => {
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(1536)).toBe("1.5 KB");
    expect(formatBytes(50 * 1024 * 1024)).toBe("50 MB");
    expect(formatSize(300000)).toBe("293 KB");
  });
});

describe("api helpers", () => {
  it("parses key=value and JSON parameters", () => {
    expect(parseParameters("")).toBeNull();
    expect(parseParameters("a=1, b=x")).toEqual({ a: 1, b: "x" });
    expect(parseParameters('{"a": [1]}')).toEqual({ a: [1] });
    expect(() => parseParameters("oops")).toThrow(/key=value/);
  });
  it("reads entity refs from hrefs", () => {
    expect(refFromHref("http://x/sovd/v1/apps/engine_control")).toEqual({ kind: "app", id: "engine_control" });
    expect(refFromHref("http://x/sovd/v1/components/ecu%201/")).toEqual({ kind: "component", id: "ecu 1" });
    expect(refFromHref("http://x/sovd/v1/")).toBeNull();
  });
  it("shows values and errors as text", () => {
    expect(valueText({ value: "4.2.0" })).toBe("4.2.0");
    expect(valueText([1, 2])).toBe("1, 2");
    expect(valueText({ a: 1, b: 2 })).toBe('{"a":1,"b":2}');
    expect(errorText({ kind: "not_connected" })).toBe("Not connected to a SOVD server.");
    expect(errorText({ kind: "sovd", message: "boom" })).toBe("boom");
  });
});
