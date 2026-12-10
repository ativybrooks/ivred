# Manual tests and open checks

What a person still has to do or confirm. Items are added as work goes on;
tick them when done.

## v2.1.0 (rc3)

- [ ] Your manual test pass on 2.1.0-rc3, then tag v2.1.0.

## v2.2

- [ ] Phone and card labels for SROIE (`tools/labels/`) were made by one
      person in one pass; a second look at a sample would make the
      numbers firmer.
- [ ] FUNSD phone marks: two ticked numbers ("317 845...") may be phone
      numbers or document numbers; not settled.
- [ ] Manual test pass on 2.2.0-rc1, then tag v2.2.0 (I only publish the
      rc as a pre-release).
- [ ] The new rules in the app, with made-up documents: a seed phrase, a
      `postgres://user:pw@host` URL, a passport MRZ, a DNI, a date of birth
      after "nato il", a plate after "targa", a BIC next to an IBAN.
- [ ] Speed of the second OCR engine on your PC with real scans and phone
      photos (measured: about 0.5 s more per small image; large scans take
      longer). Is waiting for the analysis still acceptable?
- [ ] Receipts: about 8 in 100 still show an unticked bare digit run (an
      item code), on purpose (an unlabelled phone number must stay
      visible). Is that acceptable?
- [ ] The "Missed detection" issue form renders on GitHub once v2.2 is on
      master (New issue > Missed detection).
- [ ] The zip is about 24 MB (was 8 MB); SmartScreen and antivirus
      reaction to the larger exe.

## v3.0 (Live mode)

- [ ] Manual test pass on 3.0.0-rc1, then tag v3.0.0 (only the rc is
      published, as a pre-release).
- [ ] Share the "IVRed Live" mirror in a real call (Teams, Zoom, Meet):
      the others see the redacted mirror, and IVRed's own window stays
      hidden from the share.
- [ ] Real apps with made-up data: a browser page, Outlook or another
      mail client, a PDF viewer, a terminal, dark themes. Every detected
      value is black in the mirror, also while scrolling and typing.
- [ ] Windows PrintWindow can't capture (the mirror shows "Paused" or
      stays black): some GPU-rendered apps, minimised windows. Note which.
- [ ] CPU use during a call on a normal PC (not measured; frame time here
      80-124 ms).
- [ ] Two monitors, and display scaling above 100%: the mirror shows the
      whole window and the boxes line up.
- [ ] The window list in the picker: no junk or invisible windows, and
      the window you want is there.
- [ ] Locking My info while Live is on, and closing the mirror window,
      both behave as expected (Start is off while locked; closing the
      mirror stops Live).
- [ ] The Notepad tab "live_fake.txt" (made-up data, used for testing
      Live mode) can be closed without saving.

## v3.0.0-rc2

- [ ] Live mode with text selected in the shared window (drag over a
      value, over part of it, over the line next to it; light and dark
      themes; a browser's selection colour too): nothing readable in the
      mirror. Boxes are wider than in rc1 by design.
- [ ] Live mode frame rate with two OCR readings (about 7 a second here,
      137 ms each): still fine to share?
- [ ] 04_my_info.pdf with the single My info entry "Giulia", Hide length
      off and on: "Giuliana" on the near-miss line isn't marked, and no
      box leaves part of a word readable ("Fe|rraresi").
- [ ] Live mode on Notepad, Edge and a terminal (tools/live_apps.ps1
      opens them with fake data): put the caret inside and next to each
      value, and type a little: nothing readable in the mirror, boxes
      don't flicker.
- [ ] Live mode on a window left still for a minute: CPU use drops
      (Task Manager) and the mirror stays up.
- [ ] `gh attestation verify ivred-v3.0.0-rc2-windows-x64.zip -R
      ativybrooks/ivred` passes on the downloaded zip.
