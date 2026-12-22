// Une passe de flou de boite le long des colonnes : la formule de
// `atelier::flou::boite_1d`, au bit pres. Source et destination distinctes.
// Un groupe couvre 64 pixels voisins d'une ligne, quel que soit le sens du
// flou : la memoire est lue par lignes de cache entieres.
//
// s[0:1] source   s[2:3] destination   s4 octets d'une ligne
// s5 largeur   s6 hauteur   s7 rayon   s8 inverse de 2r+1 (2^32 / d, au-dessus)
// s9 (2r+1) / 2   s10 groupe   s11 rangee   v0 rang dans le groupe
	s_lshl_b32 s10, s10, 6
	v_add_u32_e32 v0, s10, v0
	v_cmp_gt_u32_e32 vcc, s5, v0
	s_and_b64 exec, exec, vcc
	s_cbranch_execz fin
	s_mul_i32 s12, s11, s4
	s_add_u32 s2, s2, s12
	s_addc_u32 s3, s3, 0
	s_sub_i32 s14, s6, 1
	v_lshlrev_b32_e32 v4, 2, v0
	s_sub_i32 s13, 0, s7
	s_mov_b32 s15, 0x00ff00ff
	v_mov_b32_e32 v5, 0
	v_mov_b32_e32 v6, 0
boucle:
	s_add_i32 s12, s11, s13
	s_max_i32 s12, s12, 0
	s_min_i32 s12, s12, s14
	s_mul_i32 s12, s12, s4
	s_add_u32 s16, s0, s12
	s_addc_u32 s17, s1, 0
	global_load_dword v2, v4, s[16:17]
	s_waitcnt vmcnt(0)
	v_and_b32_e32 v3, s15, v2
	v_add_u32_e32 v5, v5, v3
	v_bfe_u32 v3, v2, 8, 8
	v_add_u32_e32 v6, v6, v3
	s_add_i32 s13, s13, 1
	s_cmp_le_i32 s13, s7
	s_cbranch_scc1 boucle
	v_lshrrev_b32_e32 v1, 16, v5
	v_and_b32_e32 v2, 0xffff, v5
	v_add_u32_e32 v1, s9, v1
	v_add_u32_e32 v2, s9, v2
	v_add_u32_e32 v3, s9, v6
	v_mul_hi_u32 v1, v1, s8
	v_mul_hi_u32 v2, v2, s8
	v_mul_hi_u32 v3, v3, s8
	v_lshl_or_b32 v1, v1, 16, v2
	v_lshl_or_b32 v1, v3, 8, v1
	v_lshlrev_b32_e32 v0, 2, v0
	global_store_dword v0, v1, s[2:3]
fin:
	s_endpgm
