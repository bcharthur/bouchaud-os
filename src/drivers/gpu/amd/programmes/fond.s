// Le fond vivant : la formule de `atelier::fond_anime::Champ::ligne`, au bit
// pres. Un groupe couvre 64 pixels voisins d'une ligne, soit deux mailles.
//
// s[0:1] image   s[2:3] surface, meme forme que l'image, lignes sans vide
// s[4:5] poids de Catmull-Rom (32 x 4 mots), puis noeuds (deplacement, gain)
// s6 largeur | hauteur << 16   s7 x0 | x1 << 16   s8 y0 | colonnes << 16
// s9 groupe   s10 rangee   v0 rang dans le groupe
//
// Avec VERRE (`verre.s`) : s9 place, en octets depuis l'image, du mot double du
// pixel (0, 0) dans le calque pose par-dessus ; s10 groupe, s11 rangee. Chaque
// pixel du calque, lignes de 512 : sa couleur ARGB, puis ou lire le fond
// (0 : l'image nette ; sinon l'ecart jusqu'a l'image floutee).
.macro colonne c, d, g
	// Quatre rangees de noeuds, puis division par 32 vers zero.
	s_mul_i32 \d, s16, s[24+2*\c]
	s_mul_i32 s12, s17, s[32+2*\c]
	s_add_i32 \d, \d, s12
	s_mul_i32 s12, s18, s[40+2*\c]
	s_add_i32 \d, \d, s12
	s_mul_i32 s12, s19, s[48+2*\c]
	s_add_i32 \d, \d, s12
	s_ashr_i32 s12, \d, 31
	s_and_b32 s12, s12, 31
	s_add_i32 \d, \d, s12
	s_ashr_i32 \d, \d, 5
	s_mul_i32 \g, s16, s[25+2*\c]
	s_mul_i32 s12, s17, s[33+2*\c]
	s_add_i32 \g, \g, s12
	s_mul_i32 s12, s18, s[41+2*\c]
	s_add_i32 \g, \g, s12
	s_mul_i32 s12, s19, s[49+2*\c]
	s_add_i32 \g, \g, s12
	s_ashr_i32 s12, \g, 31
	s_and_b32 s12, s12, 31
	s_add_i32 \g, \g, s12
	s_ashr_i32 \g, \g, 5
.endm
.macro interpole r, c0, c1, c2
	// Maille de gauche ou de droite du groupe : c0 * 32 + (c1 - c0) * fx.
	s_sub_i32 s12, \c1, \c0
	s_sub_i32 s13, \c2, \c1
	v_mov_b32_e32 v3, s12
	v_mov_b32_e32 v4, s13
	v_cndmask_b32_e32 v3, v3, v4, vcc
	s_lshl_b32 s12, \c0, 5
	s_lshl_b32 s13, \c1, 5
	v_mov_b32_e32 v4, s12
	v_mov_b32_e32 v5, s13
	v_cndmask_b32_e32 v4, v4, v5, vcc
	v_mad_i32_i24 \r, v3, v1, v4
	v_ashrrev_i32_e32 \r, 10, \r
.endm
.ifdef VERRE
	s_mov_b32 s22, s9
	s_mov_b32 s9, s10
	s_mov_b32 s10, s11
.endif
	s_and_b32 s20, s8, 0xffff
	s_add_u32 s10, s10, s20
	s_lshr_b32 s8, s8, 16
	s_lshr_b32 s21, s7, 16
	s_and_b32 s7, s7, 0xffff
	s_andn2_b32 s14, s7, 63
	s_lshl_b32 s9, s9, 6
	s_add_u32 s9, s9, s14
	v_add_u32_e32 v2, s9, v0
	v_cmp_le_u32_e32 vcc, s7, v2
	s_and_b64 exec, exec, vcc
	v_cmp_gt_u32_e32 vcc, s21, v2
	s_and_b64 exec, exec, vcc
	s_cbranch_execz fin
	s_lshr_b32 s15, s6, 16
	s_and_b32 s6, s6, 0xffff
	// Poids de la ligne, puis quatre noeuds de chacune des quatre rangees.
	s_and_b32 s12, s10, 31
	s_lshl_b32 s12, s12, 4
	s_load_dwordx4 s[16:19], s[4:5], s12
	s_lshr_b32 s12, s10, 5
	s_mul_i32 s12, s12, s8
	s_lshr_b32 s13, s9, 5
	s_add_u32 s12, s12, s13
	s_lshl_b32 s12, s12, 3
	s_add_u32 s12, s12, 512
	s_lshl_b32 s8, s8, 3
	s_load_dwordx8 s[24:31], s[4:5], s12
	s_add_u32 s12, s12, s8
	s_load_dwordx8 s[32:39], s[4:5], s12
	s_add_u32 s12, s12, s8
	s_load_dwordx8 s[40:47], s[4:5], s12
	s_add_u32 s12, s12, s8
	s_load_dwordx8 s[48:55], s[4:5], s12
	s_waitcnt lgkmcnt(0)
	colonne 0, s56, s57
	colonne 1, s58, s59
	colonne 2, s60, s61
	v_and_b32_e32 v1, 31, v0
	v_cmp_lt_u32_e32 vcc, 31, v0
	interpole v6, s56, s58, s60
	interpole v7, s57, s59, s61
	// Rangee lue et part de la suivante.
	s_lshl_b32 s12, s10, 8
	v_add_u32_e32 v6, s12, v6
	v_ashrrev_i32_e32 v8, 8, v6
	v_and_b32_e32 v6, 0xff, v6
	s_sub_i32 s13, s15, 1
	v_max_i32_e32 v8, 0, v8
	v_min_i32_e32 v8, s13, v8
	v_add_u32_e32 v9, 1, v8
	v_min_i32_e32 v9, s13, v9
	v_mul_u32_u24_e32 v8, s6, v8
	v_mul_u32_u24_e32 v9, s6, v9
	v_add_lshl_u32 v8, v8, v2, 2
	v_add_lshl_u32 v9, v9, v2, 2
.ifdef VERRE
	s_lshl_b32 s12, s10, 9
	v_add_lshl_u32 v12, s12, v2, 3
	v_add_u32_e32 v12, s22, v12
	global_load_dwordx2 v[12:13], v12, s[0:1]
	s_waitcnt vmcnt(0)
	v_add_u32_e32 v8, v8, v13
	v_add_u32_e32 v9, v9, v13
.endif
	global_load_dword v10, v8, s[0:1]
	global_load_dword v11, v9, s[0:1]
	// wb = gain * f >> 8, wa = gain - wb.
	v_mul_u32_u24_e32 v6, v7, v6
	v_lshrrev_b32_e32 v6, 8, v6
	v_sub_u32_e32 v7, v7, v6
	s_mov_b32 s12, 0x00ff00ff
	s_waitcnt vmcnt(0)
	v_and_b32_e32 v3, s12, v10
	v_and_b32_e32 v4, s12, v11
	v_mul_u32_u24_e32 v3, v3, v7
	v_mad_u32_u24 v3, v4, v6, v3
	v_lshrrev_b32_e32 v3, 8, v3
	v_and_b32_e32 v3, s12, v3
	v_bfe_u32 v4, v10, 8, 8
	v_bfe_u32 v5, v11, 8, 8
	v_mul_u32_u24_e32 v4, v4, v7
	v_mad_u32_u24 v4, v5, v6, v4
	v_and_b32_e32 v4, 0xff00, v4
	v_or_b32_e32 v3, v3, v4
.ifdef VERRE
	// `pixels::melange` : (x + 1 + (x >> 8)) >> 8, division exacte par 255.
	s_mov_b32 s13, 0x00010001
	v_lshrrev_b32_e32 v4, 24, v12
	v_sub_u32_e32 v5, 0xff, v4
	v_and_b32_e32 v6, s12, v3
	v_and_b32_e32 v7, s12, v12
	v_mul_u32_u24_e32 v6, v6, v5
	v_mad_u32_u24 v6, v7, v4, v6
	v_bfe_u32 v7, v3, 8, 8
	v_bfe_u32 v8, v12, 8, 8
	v_mul_u32_u24_e32 v7, v7, v5
	v_mad_u32_u24 v7, v8, v4, v7
	v_lshrrev_b32_e32 v8, 8, v6
	v_and_b32_e32 v8, s12, v8
	v_add3_u32 v6, v6, v8, s13
	v_lshrrev_b32_e32 v6, 8, v6
	v_and_b32_e32 v6, s12, v6
	v_lshrrev_b32_e32 v8, 8, v7
	v_add3_u32 v7, v7, v8, 1
	v_and_b32_e32 v7, 0xff00, v7
	v_or_b32_e32 v3, v6, v7
.endif
	s_mul_i32 s12, s10, s6
	v_add_lshl_u32 v2, s12, v2, 2
	global_store_dword v2, v3, s[2:3]
fin:
	s_endpgm
