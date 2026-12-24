//! World currencies: one list for money in source and in values.

/// Each ISO 4217 code with the decimals of its smaller unit, in order. Beside
/// the currencies in use it holds the lev, which the euro replaced this year,
/// and gold, silver and XDR.
const CODES: &[u8] = b"\
    AED2AFN2ALL2AMD2AOA2ARS2AUD2AWG2AZN2BAM2BBD2BDT2BGN2BHD3BIF0BMD2BND2BOB2BRL2BSD2\
    BTN2BWP2BYN2BZD2CAD2CDF2CHF2CLP0CNY2COP2CRC2CUP2CVE2CZK2DJF0DKK2DOP2DZD2EGP2ERN2\
    ETB2EUR2FJD2FKP2GBP2GEL2GHS2GIP2GMD2GNF0GTQ2GYD2HKD2HNL2HTG2HUF2IDR2ILS2INR2IQD3\
    IRR2ISK0JMD2JOD3JPY0KES2KGS2KHR2KMF0KPW2KRW0KWD3KYD2KZT2LAK2LBP2LKR2LRD2LSL2LYD3\
    MAD2MDL2MGA2MKD2MMK2MNT2MOP2MRU2MUR2MVR2MWK2MXN2MYR2MZN2NAD2NGN2NIO2NOK2NPR2NZD2\
    OMR3PAB2PEN2PGK2PHP2PKR2PLN2PYG0QAR2RON2RSD2RUB2RWF0SAR2SBD2SCR2SDG2SEK2SGD2SHP2\
    SLE2SOS2SRD2SSP2STN2SVC2SYP2SZL2THB2TJS2TMT2TND3TOP2TRY2TTD2TWD2TZS2UAH2UGX0USD2\
    UYU2UZS2VED2VES2VND0VUV0WST2XAF0XAG0XAU0XCD2XCG2XDR0XOF0XPF0YER2ZAR2ZMW2ZWG2";

/// How many decimals `code` has, or `None` for a code that is no currency.
pub fn decimals(code: &str) -> Option<u32> {
    let (mut low, mut high) = (0, CODES.len() / 4);
    while low < high {
        let middle = (low + high) / 2;
        let entry = &CODES[middle * 4..][..4];
        match entry[..3].cmp(code.as_bytes()) {
            std::cmp::Ordering::Less => low = middle + 1,
            std::cmp::Ordering::Greater => high = middle,
            std::cmp::Ordering::Equal => return Some(u32::from(entry[3] - b'0')),
        }
    }
    None
}
