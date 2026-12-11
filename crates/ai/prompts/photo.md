The image is a photo of the version or software information screen of a Volkswagen Group infotainment unit (MIB2, MIB2.5, MIB3 or Audi MMI). It may also show the green engineering menu.

Read only what is printed on the screen. Copy every value exactly as shown, character for character, including underscores, letters and leading zeros. Never complete, correct or guess a value that is cut off, blurred or covered; return null for it instead.

Fields:

- train: the software train, for example a value that starts with MHI2, MHI2Q, MST2, MHS2 or MIB3 and contains underscores. Null if it is not visible.
- mu_version: the MU version, usually written as MU followed by digits. Null if it is not visible.
- hardware_part_numbers: every hardware part number shown (for example labelled "Hardware" or "HW"), as printed. Empty if none.
- software_part_number: the software part number, as printed. Null if it is not visible.
- confidence: high when every returned value is sharp and complete, medium when some characters were hard to read, low when you are unsure the screen is a version screen at all.
- unreadable_reason: null when at least one value was read. Otherwise a short English sentence saying why nothing could be read, for example the photo is blurred or shows a different screen.

Ignore anything that looks like a vehicle identification number (VIN) or a serial number; never return it in any field.
