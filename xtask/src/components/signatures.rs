// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
//! Recognition patterns used only on whitespace-folded copies of license texts.

pub(super) const PATTERNS: &[(&str, &str)] = &[
    (
        "BSL-1.0",
        r"(?i)Boost Software License - Version 1\.0[\s\S]*?Permission is hereby granted[\s\S]*?prepare derivative works[\s\S]*?copyright notices[\s\S]*?machine-executable object code[\s\S]*?AS IS[\s\S]*?IN NO EVENT[\s\S]*?DEALINGS IN THE SOFTWARE",
    ),
    (
        "GPL-2.0-only",
        r"(?i)GNU GENERAL PUBLIC LICENSE[\s\S]*?Version 2, June 1991[\s\S]*?0\. This License applies[\s\S]*?3\. You may copy and distribute[\s\S]*?9\. The Free Software Foundation[\s\S]*?11\. BECAUSE THE PROGRAM[\s\S]*?12\. IN NO EVENT[\s\S]*?END OF TERMS AND CONDITIONS",
    ),
    (
        "MIT",
        r"(?i)permission is hereby granted[\s\S]*?free of charge[\s\S]*?(?:copyright notice[\s\S]*?permission notice|copyright and permission notices)[\s\S]*?THE SOFTWARE IS PROVIDED[\s\S]*?AS IS[\s\S]*?WARRANT[\s\S]*?IN NO EVENT[\s\S]*?LIAB[\s\S]*?(?:SOFTWARE|PROGRAM)",
    ),
    (
        "MIT-0",
        r"(?i)permission is hereby granted[\s\S]*?free of charge[\s\S]*?THE SOFTWARE IS PROVIDED[\s\S]*?AS IS[\s\S]*?WARRANT[\s\S]*?IN NO EVENT[\s\S]*?LIAB[\s\S]*?SOFTWARE",
    ),
    (
        "Apache-2.0",
        r"(?i)Apache License[\s\S]*?Version 2\.0[\s\S]*?1\.\s*Definitions[\s\S]*?2\.\s*Grant of Copyright License[\s\S]*?3\.\s*Grant of Patent License[\s\S]*?4\.\s*Redistribution[\s\S]*?5\.\s*Submission of Contributions[\s\S]*?6\.\s*Trademarks[\s\S]*?7\.\s*Disclaimer of Warranty[\s\S]*?8\.\s*Limitation of Liability[\s\S]*?9\.\s*Accepting Warranty[\s\S]*?(?:END OF TERMS AND CONDITIONS|of your accepting any such warranty or additional liability\.)",
    ),
    (
        "LLVM-exception",
        r"(?i)LLVM Exceptions to the Apache 2\.0 License[\s\S]*?Sections 4\(a\), 4\(b\) and 4\(d\)[\s\S]*?In addition[\s\S]*?GPLv2[\s\S]*?only in their entirety[\s\S]*?Combined\s+Software",
    ),
    (
        "BSD-2-Clause",
        r"(?i)redistribution and use in source and binary forms[\s\S]*?source code must retain[\s\S]*?binary form must reproduce[\s\S]*?THIS SOFTWARE IS PROVIDED[\s\S]*?WARRANT[\s\S]*?IN NO EVENT[\s\S]*?DAMAGE",
    ),
    (
        "BSD-3-Clause",
        r"(?i)redistribution and use in source and binary forms[\s\S]*?source code must retain[\s\S]*?binary form must reproduce[\s\S]*?(?:Neither[\s\S]*?may be used|may not be used) to endorse[\s\S]*?THIS SOFTWARE IS PROVIDED[\s\S]*?WARRANT[\s\S]*?IN NO EVENT[\s\S]*?DAMAGE",
    ),
    (
        "ISC",
        r"(?i)permission to use, copy, modify, and(?:/or)? distribute[\s\S]*?copyright notice[\s\S]*?permission notice[\s\S]*?THE SOFTWARE IS PROVIDED[\s\S]*?AS IS[\s\S]*?WARRANT[\s\S]*?IN NO EVENT[\s\S]*?LIAB[\s\S]*?PERFORMANCE OF THIS SOFTWARE",
    ),
    (
        "Unicode-3.0",
        r"(?i)UNICODE LICENSE V3[\s\S]*?Permission is hereby granted[\s\S]*?copyright and permission notice[\s\S]*?THE DATA FILES AND SOFTWARE ARE PROVIDED[\s\S]*?AS IS[\s\S]*?WARRANT[\s\S]*?IN NO EVENT[\s\S]*?LIAB[\s\S]*?prior written\s+authorization of the copyright holder",
    ),
    (
        "MPL-2.0",
        r"(?i)Mozilla Public License[\s\S]*?(?:Version|v\.)\s*2\.0[\s\S]*?1\.\s*Definitions[\s\S]*?10\.4\.[\s\S]*?Exhibit A[\s\S]*?Exhibit B[\s\S]*?defined by the Mozilla Public License, v\. 2\.0",
    ),
    (
        "Unlicense",
        r"(?i)This is free and unencumbered software released into the public domain[\s\S]*?THE SOFTWARE IS PROVIDED[\s\S]*?WARRANT[\s\S]*?IN NO EVENT[\s\S]*?LIAB[\s\S]*?unlicense\.org",
    ),
    (
        "0BSD",
        r"(?i)Permission to use, copy, modify, and(?:/or)? distribute[\s\S]*?THE SOFTWARE IS PROVIDED[\s\S]*?AS IS[\s\S]*?WARRANT[\s\S]*?IN NO EVENT[\s\S]*?LIAB[\s\S]*?PERFORMANCE OF THIS SOFTWARE",
    ),
    (
        "CC0-1.0",
        r"(?i)CC0 1\.0 Universal[\s\S]*?Statement of Purpose[\s\S]*?3\. Public License Fallback[\s\S]*?4\. Limitations and Disclaimers[\s\S]*?Creative Commons is not a party to this document",
    ),
    (
        "Zlib",
        r"(?i)provided 'as-is'[\s\S]*?1\. The origin of this software must not be misrepresented[\s\S]*?2\. Altered source versions[\s\S]*?3\. This notice may not be removed or altered from any source distribution",
    ),
    (
        "GPL-3.0-only",
        r"(?i)GNU GENERAL PUBLIC LICENSE[\s\S]*?Version 3[\s\S]*?0\. Definitions[\s\S]*?16\. Limitation of Liability[\s\S]*?17\. Interpretation of Sections 15 and 16[\s\S]*?unless a warranty or assumption of liability accompanies a[\s\S]*?copy of the Program",
    ),
];
