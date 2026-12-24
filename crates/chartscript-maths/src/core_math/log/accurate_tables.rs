//! The tables of the accurate calculation of [`log`](super::log()). `scripts/core-math/tables.py` wrote them.
//!
//! Ported from `src/binary64/log/dint.h` of CORE-MATH, commit
//! 441f0ee772d5643ff21b223ebdaf320505302694.
//! Copyright (c) 2022 CERN. Author: Tom Hubrecht.
//! MIT licence, see LICENSE-CORE-MATH.

use super::super::wide128::Wide128;

/// The first step of [`INVERSES`]: 181/256 is just below the least `m`.
pub(super) const FIRST_STEP: u64 = 181;

/// For each step of 1/256 from [`FIRST_STEP`] on: a number `r`, and `-ln r`. `r` is the inverse of the step's
/// start to 64 bits, but 1 for the step that ends at 1, so that nothing cancels just below 1. In C they're the
/// entries 53 to 234 of `_INVERSE_2` and `_LOG_INV_2`.
pub(super) const INVERSES: [[Wide128; 2]; 182] = [
    [
        Wide128::plus(0, 0xB509_E68A_9B94_8220_0000_0000_0000_0000),
        Wide128::minus(2, 0xB180_1859_D562_49DE_98CE_51FF_F994_79CB),
    ],
    [
        Wide128::plus(0, 0xB40B_40B4_0B40_B40C_0000_0000_0000_0000),
        Wide128::minus(2, 0xAEAD_EEFA_CAF9_7D37_9DD6_E688_EBB1_3B01),
    ],
    [
        Wide128::plus(0, 0xB30F_6352_8917_C80C_0000_0000_0000_0000),
        Wide128::minus(2, 0xABDF_BA9E_468F_D6F9_472E_A077_49CE_6BD1),
    ],
    [
        Wide128::plus(0, 0xB216_42C8_590B_2165_0000_0000_0000_0000),
        Wide128::minus(2, 0xA915_7039_C51E_BE72_E164_C759_686A_2207),
    ],
    [
        Wide128::plus(0, 0xB11F_D3B8_0B11_FD3C_0000_0000_0000_0000),
        Wide128::minus(2, 0xA64F_04F0_B961_DF78_54F5_275C_2D15_C21E),
    ],
    [
        Wide128::plus(0, 0xB02C_0B02_C0B0_2C0C_0000_0000_0000_0000),
        Wide128::minus(2, 0xA38C_6E13_8E20_D834_D698_298A_DDDD_7F30),
    ],
    [
        Wide128::plus(0, 0xAF3A_DDC6_80AF_3ADE_0000_0000_0000_0000),
        Wide128::minus(2, 0xA0CD_A11E_AF46_390E_6324_3827_3918_DB7D),
    ],
    [
        Wide128::plus(0, 0xAE4C_415C_9882_B932_0000_0000_0000_0000),
        Wide128::minus(2, 0x9E12_93B9_998C_1DAD_3B03_5EAE_273A_855C),
    ],
    [
        Wide128::plus(0, 0xAD60_2B58_0AD6_02B6_0000_0000_0000_0000),
        Wide128::minus(2, 0x9B5B_3BB5_F088_B768_5078_BBE3_D392_BE24),
    ],
    [
        Wide128::plus(0, 0xAC76_9184_0AC7_6919_0000_0000_0000_0000),
        Wide128::minus(2, 0x98A7_8F0E_9AE7_1D87_64DE_C347_8470_7838),
    ],
    [
        Wide128::plus(0, 0xAB8F_69E2_8359_CD12_0000_0000_0000_0000),
        Wide128::minus(2, 0x95F7_83E6_E49A_9CFC_0250_04F3_EF06_3312),
    ],
    [
        Wide128::plus(0, 0xAAAA_AAAA_AAAA_AAAB_0000_0000_0000_0000),
        Wide128::minus(2, 0x934B_1089_A6DC_93C2_DF5B_B3B6_0554_E151),
    ],
    [
        Wide128::plus(0, 0xA9C8_4A47_A07F_5638_0000_0000_0000_0000),
        Wide128::minus(2, 0x90A2_2B68_75C6_A1F8_8E91_AEBA_609C_8876),
    ],
    [
        Wide128::plus(0, 0xA8E8_3F57_17C0_A8E9_0000_0000_0000_0000),
        Wide128::minus(2, 0x8DFC_CB1A_D35C_A6EF_9947_BDB6_DDCA_F59A),
    ],
    [
        Wide128::plus(0, 0xA80A_80A8_0A80_A80B_0000_0000_0000_0000),
        Wide128::minus(2, 0x8B5A_E65D_67DB_9ACF_7BA5_1681_26A5_8B99),
    ],
    [
        Wide128::plus(0, 0xA72F_0539_7829_CBC2_0000_0000_0000_0000),
        Wide128::minus(2, 0x88BC_7411_3F23_DEF3_BC5A_0FE3_96F4_0F1C),
    ],
    [
        Wide128::plus(0, 0xA655_C439_2D7B_73A8_0000_0000_0000_0000),
        Wide128::minus(2, 0x8621_6B3B_0B17_188C_363C_EAE8_8F72_0F1D),
    ],
    [
        Wide128::plus(0, 0xA57E_B502_95FA_D40B_0000_0000_0000_0000),
        Wide128::minus(2, 0x8389_C302_6AC3_139D_6ADD_A9D2_270F_A1F3),
    ],
    [
        Wide128::plus(0, 0xA4A9_CF1D_9683_3752_0000_0000_0000_0000),
        Wide128::minus(2, 0x80F5_72B1_3634_87BC_EDBD_0B5B_3479_D5F2),
    ],
    [
        Wide128::plus(0, 0xA3D7_0A3D_70A3_D70B_0000_0000_0000_0000),
        Wide128::minus(3, 0xFCC8_E365_9D9B_CBF1_8A0C_DF30_1431_B60B),
    ],
    [
        Wide128::plus(0, 0xA306_5E3F_AE7C_D0E1_0000_0000_0000_0000),
        Wide128::minus(3, 0xF7AD_6F26_E7FF_2EFC_9CD2_238F_75F9_69AD),
    ],
    [
        Wide128::plus(0, 0xA237_C32B_16CF_D773_0000_0000_0000_0000),
        Wide128::minus(3, 0xF298_77FF_3880_9097_2B02_0FA1_820C_948D),
    ],
    [
        Wide128::plus(0, 0xA16B_312E_A8FC_377D_0000_0000_0000_0000),
        Wide128::minus(3, 0xED89_ED86_A44A_01AB_09D4_9F96_CB88_317A),
    ],
    [
        Wide128::plus(0, 0xA0A0_A0A0_A0A0_A0A1_0000_0000_0000_0000),
        Wide128::minus(3, 0xE881_BF93_2AF3_DAC3_2524_848E_3443_E03F),
    ],
    [
        Wide128::plus(0, 0x9FD8_09FD_809F_D80A_0000_0000_0000_0000),
        Wide128::minus(3, 0xE37F_DE37_807B_84E3_5E9A_750B_6B68_781C),
    ],
    [
        Wide128::plus(0, 0x9F11_65E7_2548_13E3_0000_0000_0000_0000),
        Wide128::minus(3, 0xDE84_39C1_DEC5_687C_9D57_DA94_5B5D_0AA6),
    ],
    [
        Wide128::plus(0, 0x9E4C_AD23_DD5F_3A21_0000_0000_0000_0000),
        Wide128::minus(3, 0xD98E_C2BA_DE71_E53E_D0A9_8F2A_D65B_EE96),
    ],
    [
        Wide128::plus(0, 0x9D89_D89D_89D8_9D8A_0000_0000_0000_0000),
        Wide128::minus(3, 0xD49F_69E4_56CF_1B7A_5F53_BD2E_406E_66E7),
    ],
    [
        Wide128::plus(0, 0x9CC8_E160_C3FB_19B9_0000_0000_0000_0000),
        Wide128::minus(3, 0xCFB6_2038_44B3_209B_18CB_02F3_3F79_C16B),
    ],
    [
        Wide128::plus(0, 0x9C09_C09C_09C0_9C0A_0000_0000_0000_0000),
        Wide128::minus(3, 0xCAD2_D6E7_B80B_F915_CC50_7FB7_A3D0_BF69),
    ],
    [
        Wide128::plus(0, 0x9B4C_6F9E_F03A_3CAA_0000_0000_0000_0000),
        Wide128::minus(3, 0xC5F5_7F59_C7F4_6156_9A8B_6997_A402_BF30),
    ],
    [
        Wide128::plus(0, 0x9A90_E7D9_5BC6_09AA_0000_0000_0000_0000),
        Wide128::minus(3, 0xC11E_0B2A_8D1E_0DE1_DA63_1E83_0FD3_08FE),
    ],
    [
        Wide128::plus(0, 0x99D7_22DA_BDE5_8F07_0000_0000_0000_0000),
        Wide128::minus(3, 0xBC4C_6C2A_2263_99F6_276E_BCFB_2016_A433),
    ],
    [
        Wide128::plus(0, 0x991F_1A51_5885_FB38_0000_0000_0000_0000),
        Wide128::minus(3, 0xB780_945B_AB55_DCEA_B4C7_BC3D_3275_0FD9),
    ],
    [
        Wide128::plus(0, 0x9868_C809_868C_8099_0000_0000_0000_0000),
        Wide128::minus(3, 0xB2BA_75F4_6099_CF8F_243C_2E77_904A_FA76),
    ],
    [
        Wide128::plus(0, 0x97B4_25ED_097B_425F_0000_0000_0000_0000),
        Wide128::minus(3, 0xADFA_035A_A1ED_8FDD_5497_67E4_1031_6D2B),
    ],
    [
        Wide128::plus(0, 0x9701_2E02_5C04_B80A_0000_0000_0000_0000),
        Wide128::minus(3, 0xA93F_2F25_0DAC_67D5_9AD2_FB8D_4805_4ADD),
    ],
    [
        Wide128::plus(0, 0x964F_DA6C_0964_FDA7_0000_0000_0000_0000),
        Wide128::minus(3, 0xA489_EC19_9DAB_06F4_59FB_6CF0_ECB4_11B7),
    ],
    [
        Wide128::plus(0, 0x95A0_2568_095A_0257_0000_0000_0000_0000),
        Wide128::minus(3, 0x9FDA_2D2C_C946_5C52_6B2B_9565_F535_5180),
    ],
    [
        Wide128::plus(0, 0x94F2_094F_2094_F20A_0000_0000_0000_0000),
        Wide128::minus(3, 0x9B2F_E580_AC80_B182_011A_5B94_4ACA_8705),
    ],
    [
        Wide128::plus(0, 0x9445_8094_4580_9446_0000_0000_0000_0000),
        Wide128::minus(3, 0x968B_0864_3409_CEB9_D5C0_DA50_6A08_8482),
    ],
    [
        Wide128::plus(0, 0x939A_85C4_0939_A85D_0000_0000_0000_0000),
        Wide128::minus(3, 0x91EB_8952_4E10_0D28_BFD3_DF5C_52D6_7E77),
    ],
    [
        Wide128::plus(0, 0x92F1_1384_0497_889D_0000_0000_0000_0000),
        Wide128::minus(3, 0x8D51_5BF1_1FB9_4F22_A071_3268_840C_BCBB),
    ],
    [
        Wide128::plus(0, 0x9249_2492_4924_924A_0000_0000_0000_0000),
        Wide128::minus(3, 0x88BC_7411_3F23_DEF7_9C5A_0FE3_96F4_0F19),
    ],
    [
        Wide128::plus(0, 0x91A2_B3C4_D5E6_F80A_0000_0000_0000_0000),
        Wide128::minus(3, 0x842C_C5AC_F1D0_344B_6FEC_DFA8_19B9_6092),
    ],
    [
        Wide128::plus(0, 0x90FD_BC09_0FDB_C091_0000_0000_0000_0000),
        Wide128::minus(4, 0xFF44_89CE_DEAB_2CA6_E17B_D40D_8D92_91EC),
    ],
    [
        Wide128::plus(0, 0x905A_3863_3E06_C43B_0000_0000_0000_0000),
        Wide128::minus(4, 0xF639_CC18_5088_FE62_5066_E87F_2C0F_733D),
    ],
    [
        Wide128::plus(0, 0x8FB8_23EE_08FB_823F_0000_0000_0000_0000),
        Wide128::minus(4, 0xED39_3B1C_2235_1281_FF4E_2E66_0317_D55F),
    ],
    [
        Wide128::plus(0, 0x8F17_79D9_FDC3_A219_0000_0000_0000_0000),
        Wide128::minus(4, 0xE442_C00D_E259_1B4C_E96A_B34C_E0BC_CD10),
    ],
    [
        Wide128::plus(0, 0x8E78_356D_1408_E784_0000_0000_0000_0000),
        Wide128::minus(4, 0xDB56_446D_6AD8_DF09_2811_2E35_A60E_636F),
    ],
    [
        Wide128::plus(0, 0x8DDA_5202_3769_4809_0000_0000_0000_0000),
        Wide128::minus(4, 0xD273_B205_8DE1_BD4B_36BB_F837_B4D3_20C6),
    ],
    [
        Wide128::plus(0, 0x8D3D_CB08_D3DC_B08E_0000_0000_0000_0000),
        Wide128::minus(4, 0xC99A_F2EA_CA4C_457B_EAF5_1F66_6928_44B2),
    ],
    [
        Wide128::plus(0, 0x8CA2_9C04_6514_E024_0000_0000_0000_0000),
        Wide128::minus(4, 0xC0CB_F17A_071F_80E9_396F_FDF7_6A14_7CC2),
    ],
    [
        Wide128::plus(0, 0x8C08_C08C_08C0_8C09_0000_0000_0000_0000),
        Wide128::minus(4, 0xB806_9857_5607_07A7_0A67_7B4C_8BEC_22E0),
    ],
    [
        Wide128::plus(0, 0x8B70_344A_139B_C75B_0000_0000_0000_0000),
        Wide128::minus(4, 0xAF4A_D26C_BC8E_5BEF_9E8B_8B88_A14F_F0C9),
    ],
    [
        Wide128::plus(0, 0x8AD8_F2FB_A938_6823_0000_0000_0000_0000),
        Wide128::minus(4, 0xA698_8AE9_03F5_62F1_7E85_8F08_597B_3A68),
    ],
    [
        Wide128::plus(0, 0x8A42_F870_5669_DB47_0000_0000_0000_0000),
        Wide128::minus(4, 0x9DEF_AD3E_8F73_2186_476D_3B5B_45F6_CA02),
    ],
    [
        Wide128::plus(0, 0x89AE_4089_AE40_89AF_0000_0000_0000_0000),
        Wide128::minus(4, 0x9550_2522_38BD_2468_658E_5A0B_811C_596D),
    ],
    [
        Wide128::plus(0, 0x891A_C73A_E981_9B51_0000_0000_0000_0000),
        Wide128::minus(4, 0x8CB9_DE8A_32AB_3694_97C9_8595_30A4_514C),
    ],
    [
        Wide128::plus(0, 0x8888_8888_8888_8889_0000_0000_0000_0000),
        Wide128::minus(4, 0x842C_C5AC_F1D0_344C_1FEC_DFA8_19B9_6094),
    ],
    [
        Wide128::plus(0, 0x87F7_8087_F780_87F8_0000_0000_0000_0000),
        Wide128::minus(5, 0xF751_8E00_35C3_DD92_606D_8909_3278_A931),
    ],
    [
        Wide128::plus(0, 0x8767_AB5F_34E4_7EF2_0000_0000_0000_0000),
        Wide128::minus(5, 0xE65B_9E6E_ED96_5C4F_609F_5FE2_058D_5FF2),
    ],
    [
        Wide128::plus(0, 0x86D9_0544_7A34_ACC7_0000_0000_0000_0000),
        Wide128::minus(5, 0xD577_9687_D887_E0EE_49DD_A170_56E4_5EBB),
    ],
    [
        Wide128::plus(0, 0x864B_8A7D_E6D1_D609_0000_0000_0000_0000),
        Wide128::minus(5, 0xC4A5_50A4_FD9A_19BB_3E97_660A_23CC_5402),
    ],
    [
        Wide128::plus(0, 0x85BF_3761_2CEE_3C9B_0000_0000_0000_0000),
        Wide128::minus(5, 0xB3E4_A796_A5DA_C213_07CC_A0BC_C06C_2F8E),
    ],
    [
        Wide128::plus(0, 0x8534_0853_4085_3409_0000_0000_0000_0000),
        Wide128::minus(5, 0xA335_76A1_6F1F_4C79_1210_16BD_904D_C95A),
    ],
    [
        Wide128::plus(0, 0x84A9_F9C8_084A_9F9D_0000_0000_0000_0000),
        Wide128::minus(5, 0x9297_997C_68C1_F4E6_610D_B3D4_DD42_3BC9),
    ],
    [
        Wide128::plus(0, 0x8421_0842_1084_2109_0000_0000_0000_0000),
        Wide128::minus(5, 0x820A_EC4F_3A22_2397_B9E3_AEA6_C444_EEF6),
    ],
    [
        Wide128::plus(0, 0x8399_3052_3FBE_3368_0000_0000_0000_0000),
        Wide128::minus(6, 0xE31E_9760_A557_8C6D_F9EB_2F28_4F31_C35A),
    ],
    [
        Wide128::plus(0, 0x8312_6E97_8D4F_DF3C_0000_0000_0000_0000),
        Wide128::minus(6, 0xC249_2946_4655_F482_DA5F_3CC0_B325_1DA6),
    ],
    [
        Wide128::plus(0, 0x828C_BFBE_B9A0_20A4_0000_0000_0000_0000),
        Wide128::minus(6, 0xA195_492C_C066_0519_4A18_DFF7_CDB4_AE33),
    ],
    [
        Wide128::plus(0, 0x8208_2082_0820_8209_0000_0000_0000_0000),
        Wide128::minus(6, 0x8102_B2C4_9AC2_3A86_91D0_82DC_E3DD_CD08),
    ],
    [
        Wide128::plus(0, 0x8184_8DA8_FAF0_D278_0000_0000_0000_0000),
        Wide128::minus(7, 0xC122_451C_4515_5150_B161_37F0_9A00_2B0E),
    ],
    [
        Wide128::plus(0, 0x8102_0408_1020_4082_0000_0000_0000_0000),
        Wide128::minus(7, 0x8080_ABAC_46F3_89C4_662D_417C_ED00_79C9),
    ],
    [
        Wide128::plus(0, 0x8000_0000_0000_0000_0000_0000_0000_0000),
        Wide128::ZERO,
    ],
    [
        Wide128::plus(0, 0x8000_0000_0000_0000_0000_0000_0000_0000),
        Wide128::ZERO,
    ],
    [
        Wide128::plus(1, 0xFF00_FF00_FF00_FF02_0000_0000_0000_0000),
        Wide128::plus(9, 0xFF80_5515_885E_014E_435A_B4DA_6A5B_B50F),
    ],
    [
        Wide128::plus(1, 0xFE03_F80F_E03F_80FF_0000_0000_0000_0000),
        Wide128::plus(8, 0xFF01_5358_833C_4762_BB48_1C8E_E141_6999),
    ],
    [
        Wide128::plus(1, 0xFD08_E550_0FD0_8E56_0000_0000_0000_0000),
        Wide128::plus(7, 0xBEE2_3AFC_0853_B6A8_A897_82C2_0DF3_50C2),
    ],
    [
        Wide128::plus(1, 0xFC0F_C0FC_0FC0_FC11_0000_0000_0000_0000),
        Wide128::plus(7, 0xFE05_4587_E01F_1E2B_F6D3_A69B_D5EA_B72F),
    ],
    [
        Wide128::plus(1, 0xFB18_8565_06DD_ABA7_0000_0000_0000_0000),
        Wide128::plus(6, 0x9E75_221A_352B_A751_452B_7EA6_2F21_98EA),
    ],
    [
        Wide128::plus(1, 0xFA23_2CF2_5213_8AC1_0000_0000_0000_0000),
        Wide128::plus(6, 0xBDC8_D83E_AD88_D518_7FAA_638B_5E00_EE90),
    ],
    [
        Wide128::plus(1, 0xF92F_B221_1855_A866_0000_0000_0000_0000),
        Wide128::plus(6, 0xDCFE_013D_7C8C_BFC5_632D_BAC4_6F30_D009),
    ],
    [
        Wide128::plus(1, 0xF83E_0F83_E0F8_3E11_0000_0000_0000_0000),
        Wide128::plus(6, 0xFC14_D873_C198_0236_C7E0_9E3D_E453_F5FC),
    ],
    [
        Wide128::plus(1, 0xF74E_3FC2_2C70_0F76_0000_0000_0000_0000),
        Wide128::plus(5, 0x8D86_CC49_1ECB_FE03_F177_6453_B7E8_2558),
    ],
    [
        Wide128::plus(1, 0xF660_3D98_0F66_03DB_0000_0000_0000_0000),
        Wide128::plus(5, 0x9CF4_3DCF_F5EA_FD2F_2AD9_0155_C8A7_236A),
    ],
    [
        Wide128::plus(1, 0xF574_03D5_D00F_5741_0000_0000_0000_0000),
        Wide128::plus(5, 0xAC52_DD7E_4726_A456_A47A_963A_91BB_3018),
    ],
    [
        Wide128::plus(1, 0xF489_8D5F_85BB_3951_0000_0000_0000_0000),
        Wide128::plus(5, 0xBBA2_C7B1_96E7_E224_E795_0F72_52C1_63CF),
    ],
    [
        Wide128::plus(1, 0xF3A0_D52C_BA87_2337_0000_0000_0000_0000),
        Wide128::plus(5, 0xCAE4_1876_471F_5BDE_91D0_0A41_7E33_0F8E),
    ],
    [
        Wide128::plus(1, 0xF2B9_D648_0F2B_9D66_0000_0000_0000_0000),
        Wide128::plus(5, 0xDA16_EB88_CB8D_F5FB_28A6_3ECF_B66E_94C0),
    ],
    [
        Wide128::plus(1, 0xF1D4_8BCE_E0D3_99FB_0000_0000_0000_0000),
        Wide128::plus(5, 0xE93B_5C56_D85A_9083_CE29_92BF_EA38_E76B),
    ],
    [
        Wide128::plus(1, 0xF0F0_F0F0_F0F0_F0F2_0000_0000_0000_0000),
        Wide128::plus(5, 0xF851_8600_8B15_32F9_E64B_8B77_5997_8998),
    ],
    [
        Wide128::plus(1, 0xF00F_00F0_0F00_F010_0000_0000_0000_0000),
        Wide128::plus(4, 0x83AC_C1AC_C723_8978_5A53_33C4_5B7F_442E),
    ],
    [
        Wide128::plus(1, 0xEF2E_B71F_C434_5239_0000_0000_0000_0000),
        Wide128::plus(4, 0x8B29_B775_1BD7_073B_02E0_B9EE_992F_2372),
    ],
    [
        Wide128::plus(1, 0xEE50_0EE5_00EE_5010_0000_0000_0000_0000),
        Wide128::plus(4, 0x929F_B178_50A0_B7BE_5B4D_3807_6605_16A4),
    ],
    [
        Wide128::plus(1, 0xED73_03B5_CC0E_D731_0000_0000_0000_0000),
        Wide128::plus(4, 0x9A0E_BCB0_DE8E_848E_2C1B_B082_689B_A814),
    ],
    [
        Wide128::plus(1, 0xEC97_9118_F3FC_4DA3_0000_0000_0000_0000),
        Wide128::plus(4, 0xA176_E5F5_3237_81D2_DCF9_3599_6C92_E8D4),
    ],
    [
        Wide128::plus(1, 0xEBBD_B2A5_C161_9C8D_0000_0000_0000_0000),
        Wide128::plus(4, 0xA8D8_39F8_30C1_FB40_4C73_4351_7C8A_C264),
    ],
    [
        Wide128::plus(1, 0xEAE5_6403_AB95_9010_0000_0000_0000_0000),
        Wide128::plus(4, 0xB032_C549_BA86_1D83_774E_27BC_92CE_3373),
    ],
    [
        Wide128::plus(1, 0xEA0E_A0EA_0EA0_EA10_0000_0000_0000_0000),
        Wide128::plus(4, 0xB786_9457_2B5A_5CD3_24CD_CF68_CDB2_067C),
    ],
    [
        Wide128::plus(1, 0xE939_651F_E2D8_D35D_0000_0000_0000_0000),
        Wide128::plus(4, 0xBED3_B36B_D896_6419_7C06_44D7_D9ED_08B4),
    ],
    [
        Wide128::plus(1, 0xE865_AC7B_7603_A198_0000_0000_0000_0000),
        Wide128::plus(4, 0xC61A_2EB1_8CD9_07A1_E5A1_532F_6D5A_1AC1),
    ],
    [
        Wide128::plus(1, 0xE793_72E2_25FE_30DA_0000_0000_0000_0000),
        Wide128::plus(4, 0xCD5A_1231_019D_66D7_761E_3E7B_171E_44B2),
    ],
    [
        Wide128::plus(1, 0xE6C2_B448_1CD8_568A_0000_0000_0000_0000),
        Wide128::plus(4, 0xD493_69D2_56AB_1B1F_9E91_54E1_D526_3CDA),
    ],
    [
        Wide128::plus(1, 0xE5F3_6CB0_0E5F_36CC_0000_0000_0000_0000),
        Wide128::plus(4, 0xDBC6_415D_876D_0839_3E33_C0C9_F882_4F54),
    ],
    [
        Wide128::plus(1, 0xE525_982A_F70C_880F_0000_0000_0000_0000),
        Wide128::plus(4, 0xE2F2_A47A_DE3A_18A8_A0BF_7C0B_0D8B_B4EF),
    ],
    [
        Wide128::plus(1, 0xE459_32D7_DC52_100F_0000_0000_0000_0000),
        Wide128::plus(4, 0xEA18_9EB3_659A_EAEB_93B2_A3B2_1F44_8259),
    ],
    [
        Wide128::plus(1, 0xE38E_38E3_8E38_E38F_0000_0000_0000_0000),
        Wide128::plus(4, 0xF138_3B71_5797_2F48_543F_FF0F_F4F0_AAF1),
    ],
    [
        Wide128::plus(1, 0xE2C4_A688_6A4C_2E11_0000_0000_0000_0000),
        Wide128::plus(4, 0xF851_8600_8B15_3302_5E4B_8B77_5997_8993),
    ],
    [
        Wide128::plus(1, 0xE1FC_780E_1FC7_80E3_0000_0000_0000_0000),
        Wide128::plus(4, 0xFF64_898E_DF55_D548_428C_CFC9_9271_DFFA),
    ],
    [
        Wide128::plus(1, 0xE135_A9C9_7500_E137_0000_0000_0000_0000),
        Wide128::plus(3, 0x8338_A896_52CB_714A_B247_EB86_498C_2CE7),
    ],
    [
        Wide128::plus(1, 0xE070_381C_0E07_0383_0000_0000_0000_0000),
        Wide128::plus(3, 0x86BB_F3E6_8472_CB2F_0B8B_D206_1574_7126),
    ],
    [
        Wide128::plus(1, 0xDFAC_1F74_346C_5760_0000_0000_0000_0000),
        Wide128::plus(3, 0x8A3C_2C23_3A15_6341_9027_C74F_E0E6_F64F),
    ],
    [
        Wide128::plus(1, 0xDEE9_5C4C_A037_BA58_0000_0000_0000_0000),
        Wide128::plus(3, 0x8DB9_56A9_7B3D_0143_F023_472C_D739_F9E1),
    ],
    [
        Wide128::plus(1, 0xDE27_EB2C_41F3_D9D2_0000_0000_0000_0000),
        Wide128::plus(3, 0x9133_78C8_52D6_5BE6_977E_3013_D10F_7525),
    ],
    [
        Wide128::plus(1, 0xDD67_C8A6_0DD6_7C8B_0000_0000_0000_0000),
        Wide128::plus(3, 0x94AA_97C0_FFA9_1A5D_4EE3_880F_B7D3_4429),
    ],
    [
        Wide128::plus(1, 0xDCA8_F158_C7F9_1AB9_0000_0000_0000_0000),
        Wide128::plus(3, 0x981E_B8C7_23FE_97F2_1F1C_134F_B702_D433),
    ],
    [
        Wide128::plus(1, 0xDBEB_61EE_D19C_5959_0000_0000_0000_0000),
        Wide128::plus(3, 0x9B8F_E100_F47B_A1D8_04B6_2AF1_89FC_BA0D),
    ],
    [
        Wide128::plus(1, 0xDB2F_171D_F770_291A_0000_0000_0000_0000),
        Wide128::plus(3, 0x9EFE_1587_6631_4E4F_4D71_827E_FE89_2FC8),
    ],
    [
        Wide128::plus(1, 0xDA74_0DA7_40DA_740F_0000_0000_0000_0000),
        Wide128::plus(3, 0xA269_5B66_5BE8_F338_4ECA_87C3_F0F0_6211),
    ],
    [
        Wide128::plus(1, 0xD9BA_4256_C036_6E92_0000_0000_0000_0000),
        Wide128::plus(3, 0xA5D1_B79C_D2AF_2ACA_8837_986C_EABF_BED6),
    ],
    [
        Wide128::plus(1, 0xD901_B203_6406_C80F_0000_0000_0000_0000),
        Wide128::plus(3, 0xA937_2F1D_0DA1_BD10_580E_B71E_58CD_36E5),
    ],
    [
        Wide128::plus(1, 0xD84A_598E_C915_1F44_0000_0000_0000_0000),
        Wide128::plus(3, 0xAC99_C6CC_C104_2E94_3DD5_5752_8315_838D),
    ],
    [
        Wide128::plus(1, 0xD794_35E5_0D79_435F_0000_0000_0000_0000),
        Wide128::plus(3, 0xAFF9_8385_3C9E_9E40_5F10_5039_091D_D7F5),
    ],
    [
        Wide128::plus(1, 0xD6DF_43FC_A482_F00E_0000_0000_0000_0000),
        Wide128::plus(3, 0xB356_6A13_956A_86F4_471B_1E15_74D9_FD55),
    ],
    [
        Wide128::plus(1, 0xD62B_80D6_2B80_D62D_0000_0000_0000_0000),
        Wide128::plus(3, 0xB6B0_7F38_CE90_E463_7BB2_E265_D0DE_37E1),
    ],
    [
        Wide128::plus(1, 0xD578_E97C_3F5F_E552_0000_0000_0000_0000),
        Wide128::plus(3, 0xBA07_C7AA_01BD_2648_43F9_D57B_324B_D05F),
    ],
    [
        Wide128::plus(1, 0xD4C7_7B03_531D_EC0E_0000_0000_0000_0000),
        Wide128::plus(3, 0xBD5C_4810_86C8_48DB_BB59_6B50_3040_3242),
    ],
    [
        Wide128::plus(1, 0xD417_3289_870A_C52F_0000_0000_0000_0000),
        Wide128::plus(3, 0xC0AE_050A_1ABF_56AD_2F7F_8C5F_A9C5_0D76),
    ],
    [
        Wide128::plus(1, 0xD368_0D36_80D3_680E_0000_0000_0000_0000),
        Wide128::plus(3, 0xC3FD_0329_0648_847D_3048_0BEE_4CBB_D698),
    ],
    [
        Wide128::plus(1, 0xD2BA_083B_4452_50AC_0000_0000_0000_0000),
        Wide128::plus(3, 0xC749_46F4_436A_054E_F4F5_CB53_1201_C0D3),
    ],
    [
        Wide128::plus(1, 0xD20D_20D2_0D20_D20E_0000_0000_0000_0000),
        Wide128::plus(3, 0xCA92_D4E7_A2B5_A3AD_C983_A9C5_C4B3_B135),
    ],
    [
        Wide128::plus(1, 0xD161_543E_28E5_0275_0000_0000_0000_0000),
        Wide128::plus(3, 0xCDD9_B173_EFDC_1AAA_8863_E007_C184_A1E7),
    ],
    [
        Wide128::plus(1, 0xD0B6_9FCB_D258_0D0C_0000_0000_0000_0000),
        Wide128::plus(3, 0xD11D_E0FF_15AB_18C6_D88D_83D4_CC61_3F21),
    ],
    [
        Wide128::plus(1, 0xD00D_00D0_0D00_D00E_0000_0000_0000_0000),
        Wide128::plus(3, 0xD45F_67E4_4178_C612_5486_E73C_6151_58B4),
    ],
    [
        Wide128::plus(1, 0xCF64_74A8_819E_C8EA_0000_0000_0000_0000),
        Wide128::plus(3, 0xD79E_4A74_05FF_96C3_1300_C9BE_67AE_5DA0),
    ],
    [
        Wide128::plus(1, 0xCEBC_F8BB_5B41_69CC_0000_0000_0000_0000),
        Wide128::plus(3, 0xDADA_8CF4_7DAD_236D_DFFB_833C_3409_EE7E),
    ],
    [
        Wide128::plus(1, 0xCE16_8A77_2508_0CE2_0000_0000_0000_0000),
        Wide128::plus(3, 0xDE14_33A1_6C66_B14C_DE74_4870_F54F_0F18),
    ],
    [
        Wide128::plus(1, 0xCD71_2752_A886_D243_0000_0000_0000_0000),
        Wide128::plus(3, 0xE14B_42AC_60C6_0512_4E38_EB80_92A0_1F06),
    ],
    [
        Wide128::plus(1, 0xCCCC_CCCC_CCCC_CCCE_0000_0000_0000_0000),
        Wide128::plus(3, 0xE47F_BE3C_D4D1_0D5B_2EC0_F797_FDCD_125C),
    ],
    [
        Wide128::plus(1, 0xCC29_786C_7607_F9A0_0000_0000_0000_0000),
        Wide128::plus(3, 0xE7B1_AA70_4E2E_E240_B40F_AAB6_D2AD_0841),
    ],
    [
        Wide128::plus(1, 0xCB87_27C0_65C3_93E1_0000_0000_0000_0000),
        Wide128::plus(3, 0xEAE1_0B5A_7DDC_8AD8_806B_2FC9_A803_8790),
    ],
    [
        Wide128::plus(1, 0xCAE5_D85F_1BBD_6C96_0000_0000_0000_0000),
        Wide128::plus(3, 0xEE0D_E505_5F63_EB01_90A3_3316_DF83_BA5A),
    ],
    [
        Wide128::plus(1, 0xCA45_87E6_B74F_032A_0000_0000_0000_0000),
        Wide128::plus(3, 0xF138_3B71_5797_2F4A_B43F_FF0F_F4F0_AAF1),
    ],
    [
        Wide128::plus(1, 0xC9A6_33FC_D967_300E_0000_0000_0000_0000),
        Wide128::plus(3, 0xF460_1295_52D2_FF41_E62E_3201_BB2B_BDCE),
    ],
    [
        Wide128::plus(1, 0xC907_DA4E_8711_46AE_0000_0000_0000_0000),
        Wide128::plus(3, 0xF785_6E5E_E2C9_B28A_76F2_A1B8_4190_A7DC),
    ],
    [
        Wide128::plus(1, 0xC86A_7890_0C86_A78A_0000_0000_0000_0000),
        Wide128::plus(3, 0xFAA8_52B2_5BD9_B833_A6DB_FA03_186E_0666),
    ],
    [
        Wide128::plus(1, 0xC7CE_0C7C_E0C7_CE0D_0000_0000_0000_0000),
        Wide128::plus(3, 0xFDC8_C36A_F1F1_5468_0A33_61BC_A696_504A),
    ],
    [
        Wide128::plus(1, 0xC732_93D7_89B9_F839_0000_0000_0000_0000),
        Wide128::plus(2, 0x8073_622D_6A80_E631_E897_0090_1531_6073),
    ],
    [
        Wide128::plus(1, 0xC698_0C69_80C6_980D_0000_0000_0000_0000),
        Wide128::plus(2, 0x8201_2CA5_A682_06D5_8FDE_85AF_DD2B_C88A),
    ],
    [
        Wide128::plus(1, 0xC5FE_7403_17F9_D00D_0000_0000_0000_0000),
        Wide128::plus(2, 0x838D_C2FE_6AC8_68E7_1A3F_CBDE_F401_00CB),
    ],
    [
        Wide128::plus(1, 0xC565_C87B_5F9D_4D1D_0000_0000_0000_0000),
        Wide128::plus(2, 0x8519_2713_9C87_1AF8_67BD_00C3_8061_C51F),
    ],
    [
        Wide128::plus(1, 0xC4CE_07B0_0C4C_E07C_0000_0000_0000_0000),
        Wide128::plus(2, 0x86A3_5ABC_D5BA_5901_5481_C3CB_D925_CCD2),
    ],
    [
        Wide128::plus(1, 0xC437_2F85_5D82_4CA7_0000_0000_0000_0000),
        Wide128::plus(2, 0x882C_5FCD_7256_A8C1_3905_5A65_98E7_C29E),
    ],
    [
        Wide128::plus(1, 0xC3A1_3DE6_0495_C774_0000_0000_0000_0000),
        Wide128::plus(2, 0x89B4_3814_9D45_82F5_3453_1DBA_493E_B5A6),
    ],
    [
        Wide128::plus(1, 0xC30C_30C3_0C30_C30D_0000_0000_0000_0000),
        Wide128::plus(2, 0x8B3A_E55D_5D30_701A_C63E_AB88_3717_0480),
    ],
    [
        Wide128::plus(1, 0xC278_0613_C030_9E03_0000_0000_0000_0000),
        Wide128::plus(2, 0x8CC0_696E_A11B_7B36_9436_1C9A_28D3_8A6A),
    ],
    [
        Wide128::plus(1, 0xC1E4_BBD5_95F6_E948_0000_0000_0000_0000),
        Wide128::plus(2, 0x8E44_C60B_4CCF_D7DC_1473_AA01_C777_8679),
    ],
    [
        Wide128::plus(1, 0xC152_500C_1525_00C2_0000_0000_0000_0000),
        Wide128::plus(2, 0x8FC7_FCF2_4517_946A_380C_BE76_9F2C_6793),
    ],
    [
        Wide128::plus(1, 0xC0C0_C0C0_C0C0_C0C2_0000_0000_0000_0000),
        Wide128::plus(2, 0x914A_0FDE_7BCB_2D0E_C429_ED3A_EA19_7A60),
    ],
    [
        Wide128::plus(1, 0xC030_0C03_00C0_300D_0000_0000_0000_0000),
        Wide128::plus(2, 0x92CB_0086_FBB1_CF75_A29D_47C5_0B11_82D0),
    ],
    [
        Wide128::plus(1, 0xBFA0_2FE8_0BFA_0300_0000_0000_0000_0000),
        Wide128::plus(2, 0x944A_D09E_F435_1AF1_A498_27E0_81CB_16BA),
    ],
    [
        Wide128::plus(1, 0xBF11_2A8A_D278_E8DE_0000_0000_0000_0000),
        Wide128::plus(2, 0x95C9_81D5_C4E9_24EA_4540_4F5A_A577_D6B4),
    ],
    [
        Wide128::plus(1, 0xBE82_FA0B_E82F_A0C0_0000_0000_0000_0000),
        Wide128::plus(2, 0x9747_15D7_08E9_84DD_6648_D428_40D9_E6FB),
    ],
    [
        Wide128::plus(1, 0xBDF5_9C91_700B_DF5B_0000_0000_0000_0000),
        Wide128::plus(2, 0x98C3_8E4A_A20C_27D2_8467_67EC_990D_7333),
    ],
    [
        Wide128::plus(1, 0xBD69_1047_0766_1AA4_0000_0000_0000_0000),
        Wide128::plus(2, 0x9A3E_ECD4_C3EA_A6AE_DB3A_7F6E_6087_B947),
    ],
    [
        Wide128::plus(1, 0xBCDD_535D_B1CC_5B7C_0000_0000_0000_0000),
        Wide128::plus(2, 0x9BB9_3315_FEC2_D790_7F58_9FBA_0865_790F),
    ],
    [
        Wide128::plus(1, 0xBC52_640B_C526_40BD_0000_0000_0000_0000),
        Wide128::plus(2, 0x9D32_62AB_4A2F_4E37_A1AE_6BA0_6846_FAE0),
    ],
    [
        Wide128::plus(1, 0xBBC8_408C_D630_69A2_0000_0000_0000_0000),
        Wide128::plus(2, 0x9EAA_7D2E_0FB8_7C35_FF47_2BC6_CE64_8A7D),
    ],
    [
        Wide128::plus(1, 0xBB3E_E721_A54D_880D_0000_0000_0000_0000),
        Wide128::plus(2, 0xA021_8434_353F_1DE4_D493_EFA6_3253_0ACC),
    ],
    [
        Wide128::plus(1, 0xBAB6_5610_0BAB_6562_0000_0000_0000_0000),
        Wide128::plus(2, 0xA197_7950_2740_9DAA_1DD1_D4A6_DF96_0357),
    ],
    [
        Wide128::plus(1, 0xBA2E_8BA2_E8BA_2E8D_0000_0000_0000_0000),
        Wide128::plus(2, 0xA30C_5E10_E2F6_13E4_9BD9_BD99_E39A_20B3),
    ],
    [
        Wide128::plus(1, 0xB9A7_862A_0FF4_6589_0000_0000_0000_0000),
        Wide128::plus(2, 0xA480_3402_004E_865C_31CB_E0E8_8241_16CD),
    ],
    [
        Wide128::plus(1, 0xB921_43FA_36F5_E02F_0000_0000_0000_0000),
        Wide128::plus(2, 0xA5F2_FCAB_BBC5_06D8_68CA_4FB7_EC32_3D74),
    ],
    [
        Wide128::plus(1, 0xB89B_C36C_E3E0_453B_0000_0000_0000_0000),
        Wide128::plus(2, 0xA764_B993_0013_4D79_0D04_D104_7430_1862),
    ],
    [
        Wide128::plus(1, 0xB817_02E0_5C0B_8171_0000_0000_0000_0000),
        Wide128::plus(2, 0xA8D5_6C39_6FC1_684C_01EB_067D_578C_4756),
    ],
    [
        Wide128::plus(1, 0xB793_00B7_9300_B794_0000_0000_0000_0000),
        Wide128::plus(2, 0xAA45_161D_6E93_167B_9B08_1CF7_2249_F5B2),
    ],
    [
        Wide128::plus(1, 0xB70F_BB5A_19BE_365A_0000_0000_0000_0000),
        Wide128::plus(2, 0xABB3_B8BA_2AD3_62A1_1DB6_506C_C17A_01F5),
    ],
    [
        Wide128::plus(1, 0xB68D_3134_0E43_07D9_0000_0000_0000_0000),
        Wide128::plus(2, 0xAD21_5587_A67F_0CDF_E890_422C_B86B_7CB1),
    ],
    [
        Wide128::plus(1, 0xB60B_60B6_0B60_B60C_0000_0000_0000_0000),
        Wide128::plus(2, 0xAE8D_EDFA_C04E_5282_AC70_7B8F_FC22_B3E8),
    ],
    [
        Wide128::plus(1, 0xB58A_4855_18D1_E7E5_0000_0000_0000_0000),
        Wide128::plus(2, 0xAFF9_8385_3C9E_9E3F_C510_5039_091D_D7F8),
    ],
    [
        Wide128::plus(1, 0xB509_E68A_9B94_8220_0000_0000_0000_0000),
        Wide128::plus(2, 0xB164_1795_CE3C_A978_FAF9_1530_0E51_7393),
    ],
];

/// The coefficients of `z^13` down to `z` of a polynomial near `ln (1 + z)`, made by CORE-MATH with Sollya. In C
/// it's `P_2`.
pub(super) const POLYNOMIAL: [Wide128; 13] = [
    Wide128::plus(4, 0x99DF_88A0_4308_13CA_A1CF_FB6E_966A_70F6),
    Wide128::minus(4, 0xAAA0_2D43_F696_C3E4_4DBE_7546_67B6_BC48),
    Wide128::plus(4, 0xBA2E_7A1E_AF85_6174_70E5_C5A5_EBBE_0226),
    Wide128::minus(4, 0xCCCC_CCB9_EC01_7492_F934_E28D_924E_76D4),
    Wide128::plus(4, 0xE38E_38E3_807C_FA4B_C976_E6CB_D22E_203F),
    Wide128::minus(4, 0xFFFF_FFFF_FFF9_24CC_05B3_08E3_9FA7_DFB5),
    Wide128::plus(3, 0x9249_2492_4924_911D_862B_C3D3_3ABB_3649),
    Wide128::minus(3, 0xAAAA_AAAA_AAAA_AAAA_6637_FD4B_1974_3EEC),
    Wide128::plus(3, 0xCCCC_CCCC_CCCC_CCCC_CCC2_CA18_B08F_E343),
    Wide128::minus(3, 0xFFFF_FFFF_FFFF_FFFF_FFFF_FF22_4582_3AE0),
    Wide128::plus(2, 0xAAAA_AAAA_AAAA_AAAA_AAAA_AAAA_A5C4_8B54),
    Wide128::minus(2, 0xFFFF_FFFF_FFFF_FFFF_FFFF_FFFF_FFFF_EBD8),
    Wide128::plus(0, 0x8000_0000_0000_0000_0000_0000_0000_0000),
];
