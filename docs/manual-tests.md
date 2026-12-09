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
