#!/usr/bin/env bash
# Runs as root inside the container; only the program under test runs as "tester".
# Usage: test.sh <part>; each part is independent and gets its own container.
set -u
P=/app/print_proto
T=/tmp/t
OUT=/out
EVE=/tmp/eve
# Mounted by run.sh: the printed PDFs are kept here.
RESULTS=/results
failed=0
mkdir -p $T $OUT $EVE $RESULTS
# Hand the results back to whoever owns the mounted folder.
trap 'chown -R "$(stat -c %u:%g $RESULTS)" $RESULTS' EXIT
chmod 777 $T $OUT $EVE
cd $T

user() { setpriv --reuid=tester --regid=tester --init-groups env HOME=/home/tester "$@"; }
pass() { echo "ok   $*"; }
fail() { echo "FAIL $*"; failed=1; }
# expect <name> <pattern> <text>
expect() { if grep -qE -- "$2" <<<"$3"; then pass "$1"; else fail "$1: $(tr '\n' ' ' <<<"$3")"; fi; }
value() { sed -n "s/^$1: //p" <<<"$2"; }
last_job() { lpstat -W all -o 2>/dev/null | sed -n 's/^[^ ]*-\([0-9]*\) .*/\1/p' | sort -n | tail -1; }
job_attributes() { ipptool -tv "ipp://localhost/jobs/$(last_job)" get-job-attributes.test; }
# Everything our user wrote since the marker, apart from the virtual printers.
leftovers() {
  find / -xdev -newer $T/marker -user tester ! -path '/proc/*' ! -path "$OUT*" ! -path "$EVE*" 2>/dev/null
}

for n in 1 109 300; do $P generate $n $T/$n.pdf; done
chmod 644 $T/*.pdf

# check <name> <pages> [--ranges r] [--copies n] [--duplex d], extra verify args follow the same
check() {
  local name=$1 pages=$2 queue=$3 dir=$4
  shift 4
  rm -f "$dir"/*
  touch $T/marker
  local out printed duplex=()
  out=$(user timeout 900 $P print $T/$pages.pdf --printer "$queue" "$@" 2>&1)
  if ! grep -q '^result: Ok' <<<"$out"; then
    fail "$name: $(tr '\n' ' ' <<<"$out")"
    return
  fi
  local left
  left=$(leftovers)
  [ -z "$left" ] || fail "$name: left files behind: $left"
  local verify_args=()
  while [ $# -gt 0 ]; do
    case $1 in
      --ranges) verify_args+=("$1" "$2") ;;
      # A driverless printer makes the copies itself: it gets one set and the
      # copies attribute, which is checked separately.
      --copies) [ "$queue" = eve ] || verify_args+=("$1" "$2") ;;
    esac
    shift 2
  done
  printed=("$dir"/*.pdf)
  if [ ${#printed[@]} -ne 1 ] || [ ! -f "${printed[0]}" ]; then
    fail "$name: expected one output file, found: $(ls "$dir" | tr '\n' ' ')"
    return
  fi
  local verdict slug
  slug=$(tr -c 'a-zA-Z0-9\n' - <<<"$name")
  cp "${printed[0]}" "$RESULTS/$slug.pdf"
  cp $T/$pages.pdf "$RESULTS/original-$pages.pdf"
  verdict=$($P verify $T/$pages.pdf "${printed[0]}" "${verify_args[@]}")
  if grep -q '^PASS' <<<"$verdict"; then
    pass "$name: $(value elapsed_s "$out") s, peak $(value peak_mib "$out") MiB, $(head -n -1 <<<"$verdict" | tail -1)"
  else
    fail "$name: $(tr '\n' ' ' <<<"$verdict")"
  fi
}

# letter_default <queue> <output dir> <name>: the PDF's paper wins over the queue's.
letter_default() {
  lpadmin -p "$1" -o PageSize=Letter
  expect "$3: queue is set to Letter" 'PageSize/.*\*Letter( |$)' "$(lpoptions -p "$1" -l)"
  check "$3: A4 stays A4" 109 "$1" "$2" --ranges 1-4
}

# cancel <name> <after pages>
cancel() {
  rm -f $OUT/*
  local out
  out=$(user $P print $T/300.pdf --printer PDF --cancel-after-pages "$2" 2>&1)
  expect "$1: reports Cancelled" 'result: Err\(Cancelled\)' "$out"
  sleep 5
  expect "$1: job is canceled in CUPS" 'job-state \(enum\) = canceled' "$(job_attributes)"
  if [ -z "$(ls $OUT)" ]; then pass "$1: nothing printed"; else fail "$1: output exists: $(ls $OUT)"; fi
}
# What job $1 of the driverless printer arrived with.
eve_job() {
  cat >$T/job.test <<'END'
{
  OPERATION Get-Job-Attributes
  GROUP operation-attributes-tag
  ATTR charset attributes-charset utf-8
  ATTR language attributes-natural-language en
  ATTR uri printer-uri $uri
  ATTR integer job-id $job
  ATTR keyword requested-attributes all
}
END
  ipptool -tv -d "job=$1" ipp://localhost:8631/ipp/print $T/job.test
}

start_cups() {
  sed -i 's/^Out .*/Out \/out/' /etc/cups/cups-pdf.conf
  echo "Label 1" >>/etc/cups/cups-pdf.conf
  cupsd
  for _ in $(seq 50); do lpstat -r 2>/dev/null | grep -q "is running" && break; sleep 0.2; done
  for q in $(lpstat -e 2>/dev/null); do lpadmin -x "$q"; done
}

add_pdf_queue() {
  ppd=$(lpinfo -m | grep -i 'cups-pdf' | grep -i '_opt' | head -1 | cut -d' ' -f1)
  lpadmin -p PDF -E -v cups-pdf:/ -m "$ppd"
  lpadmin -d PDF
}

cups_pdf() {
  start_cups
  add_pdf_queue
  echo "--- cups-pdf"
}

part_setup() {
  echo "--- CUPS not running"
  expect "list printers says CUPS is not running" "cannot connect to CUPS" "$(user $P printers 2>&1)"
  expect "print says CUPS is not running" 'result: Err\(Failed\("cannot connect' \
    "$(user $P print $T/1.pdf --printer PDF 2>&1)"

  start_cups
  echo "--- no printers"
  out=$(user $P printers 2>&1)
  if [ -z "$out" ]; then pass "printer list is empty"; else fail "printer list: $out"; fi
  expect "print reports NoPrinter" 'result: Err\(NoPrinter\)' "$(user $P print $T/1.pdf --printer PDF 2>&1)"
  expect "no default printer" 'NoPrinter' "$(user $P print $T/1.pdf 2>&1)"

  add_pdf_queue
  expect "printer list marks the default" 'PDF.*\(default\)' "$(user $P printers 2>&1)"
  expect "unknown printer" 'PrinterNotFound' "$(user $P print $T/1.pdf --printer nothing 2>&1)"
}

part_pages() {
  cups_pdf
  for n in 1 109; do check "$n pages" $n PDF $OUT; done
}

part_large() {
  cups_pdf
  check "300 pages" 300 PDF $OUT
}

part_options() {
  cups_pdf
  check "ranges 1-5,9,100-109" 109 PDF $OUT --ranges 1-5,9,100-109
  check "3 collated copies of pages 1-7" 109 PDF $OUT --ranges 1-7 --copies 3
  for sides in long:two-sided-long-edge short:two-sided-short-edge off:one-sided; do
    check "duplex ${sides%:*}" 109 PDF $OUT --ranges 1-4 --duplex "${sides%:*}"
    expect "sides=${sides#*:} reaches the queue" "sides \(keyword\) = ${sides#*:}" "$(job_attributes)"
  done
  letter_default PDF $OUT "Letter default"
}

part_failures() {
  cups_pdf
  cancel "cancel while sending" 100
  cancel "cancel while CUPS processes" 100000

  echo "--- failures"
  cupsdisable PDF
  out=$(user $P print $T/300.pdf --printer PDF 2>&1)
  expect "stopped queue reports Held ($(value elapsed_s "$out") s)" 'result: Err\(Held\("the printer is stopped' "$out"
  expect "stopped queue keeps the job" 'job-state \(enum\) = pending' "$(job_attributes)"
  /usr/bin/cancel -a PDF
  cupsenable PDF

  cupsreject PDF
  expect "rejecting queue reports Failed" 'result: Err\(Failed\("CUPS refused the job' \
    "$(user $P print $T/1.pdf --printer PDF 2>&1)"
  cupsaccept PDF

  printf '#!/bin/sh\n[ $# -eq 0 ] && exit 0\nexit 1\n' >/usr/lib/cups/backend/broken
  chmod 755 /usr/lib/cups/backend/broken
  lpadmin -p broken -E -v broken:/ -m "$ppd" -o printer-error-policy=abort-job
  expect "failing printer reports Failed" 'result: Err\(Failed\("CUPS (aborted|stopped) the job' \
    "$(user $P print $T/1.pdf --printer broken 2>&1)"

  lpadmin -p offline -E -v socket://127.0.0.1:9 -m "$ppd"
  out=$(user timeout 120 $P print $T/1.pdf --printer offline 2>&1)
  expect "unreachable printer reports Held ($(value elapsed_s "$out") s)" 'result: Err\(Held' "$out"
  /usr/bin/cancel -a offline

  # The driverless (IPP) backend reports an absent printer the same way.
  lpadmin -p gone -E -v ipp://127.0.0.1:9/ipp/print -m "$ppd"
  out=$(user timeout 120 $P print $T/1.pdf --printer gone 2>&1)
  expect "unreachable IPP printer reports Held ($(value elapsed_s "$out") s)" 'result: Err\(Held' "$out"
  /usr/bin/cancel -a gone
}

part_eve() {
  start_cups
  echo "--- driverless (ippeveprinter)"
  # ippeveprinter does not start without DNS-SD, even on loopback only.
  mkdir -p /run/dbus
  dbus-daemon --system --fork
  avahi-daemon -D
  sleep 1
  user ippeveprinter -v -p 8631 -n localhost -d $EVE -k -f application/pdf -2 Eve >$T/eve.log 2>&1 &
  for _ in $(seq 50); do
    ipptool -q ipp://localhost:8631/ipp/print get-printer-attributes.test && break
    sleep 0.2
  done
  # The driverless PPD is generated in the background, and now and then never
  # appears: then ask again.
  for _ in 1 2 3; do
    lpadmin -p eve -E -v ipp://localhost:8631/ipp/print -m everywhere 2>/dev/null
    for _ in $(seq 100); do grep -qs cupsFilter /etc/cups/ppd/eve.ppd && break 2; sleep 0.2; done
  done
  expect "driverless queue is set up" 'application/pdf' "$(cat /etc/cups/ppd/eve.ppd 2>&1)"
  for n in 1 109 300; do check "eve: $n pages" $n eve $EVE; done
  check "eve: ranges 1-5,9" 109 eve $EVE --ranges 1-5,9
  check "eve: 2 collated copies of pages 1-7" 109 eve $EVE --ranges 1-7 --copies 2
  out=$(eve_job 5)
  expect "eve: the printer receives copies=2" 'copies \(integer\) = 2' "$out"
  expect "eve: the printer is asked to collate" 'separate-documents-collated-copies' "$out"
  check "eve: duplex long" 109 eve $EVE --ranges 1-4 --duplex long
  expect "eve: the printer receives two-sided-long-edge" 'two-sided-long-edge' \
    "$(eve_job 6)"
  # Last: the job numbers above are fixed.
  letter_default eve $EVE "eve: Letter default"
}

declare -F "part_${1-}" >/dev/null || { echo "usage: test.sh <part>"; exit 2; }
"part_$1"
[ $failed -eq 0 ] && echo "ALL PASSED" || echo "SOME TESTS FAILED"
exit $failed
