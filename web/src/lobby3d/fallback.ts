import * as THREE from 'three';

/**
 * Graceful procedural Three.js fallback for the Xuan-paper scroll board
 * in case /models/ink_scroll_board.glb cannot be fetched.
 */
export function createFallbackScrollBoard(): THREE.Group {
  const root = new THREE.Group();
  root.name = 'Ink_Scroll_Board_Fallback';

  // Curved parchment sheet
  const paperGeo = new THREE.PlaneGeometry(3.4, 1.95, 24, 10);
  const pos = paperGeo.attributes.position;
  for (let i = 0; i < pos.count; i++) {
    const x = pos.getX(i);
    const y = pos.getY(i);
    const z = 0.04 * Math.sin(x * 1.45) + 0.02 * Math.cos(x * 2.4) + 0.015 * Math.cos(y * 1.8);
    pos.setZ(i, z);
  }
  paperGeo.computeVertexNormals();

  const paperMat = new THREE.MeshStandardMaterial({
    color: 0xf6f0e4,
    roughness: 0.85,
    metalness: 0.0,
    side: THREE.DoubleSide,
  });
  const paperMesh = new THREE.Mesh(paperGeo, paperMat);
  paperMesh.rotation.x = -Math.PI / 2;
  paperMesh.receiveShadow = true;
  paperMesh.castShadow = true;
  root.add(paperMesh);

  // Left & right rosewood rollers + brushed brass endcaps
  const woodMat = new THREE.MeshStandardMaterial({ color: 0x4b2616, roughness: 0.36, metalness: 0.05 });
  const brassMat = new THREE.MeshStandardMaterial({ color: 0xc59a4c, roughness: 0.28, metalness: 0.86 });
  const rollerGeo = new THREE.CylinderGeometry(0.062, 0.062, 2.35, 20);
  const capGeo = new THREE.CylinderGeometry(0.068, 0.056, 0.22, 20);

  for (const sign of [-1, 1]) {
    const roller = new THREE.Mesh(rollerGeo, woodMat);
    roller.rotation.x = Math.PI / 2;
    roller.position.set(sign * 1.76, -0.02, 0);
    roller.castShadow = true;
    root.add(roller);

    for (const end of [-1, 1]) {
      const cap = new THREE.Mesh(capGeo, brassMat);
      cap.rotation.x = Math.PI / 2;
      cap.position.set(sign * 1.76, -0.02, end * 1.24);
      cap.castShadow = true;
      root.add(cap);
    }
  }

  return root;
}

/**
 * Graceful procedural Three.js fallback for the 5 named game piece clusters
 * matching exact node names: Piece_Gomoku, Piece_Xiangqi, Piece_Chess, Piece_Doudizhu, Piece_Junqi.
 */
export function createFallbackScholarPieces(): THREE.Group {
  const root = new THREE.Group();
  root.name = 'Scholar_Pieces_Fallback';

  // 1. Piece_Gomoku — Obsidian & celadon-jade Go stones
  const gomoku = new THREE.Group();
  gomoku.name = 'Piece_Gomoku';
  gomoku.position.set(-0.98, 0.24, 0.26);
  const stoneGeo = new THREE.SphereGeometry(0.15, 20, 14);
  stoneGeo.scale(1, 0.42, 1);
  const obsidianMat = new THREE.MeshStandardMaterial({ color: 0x181a1e, roughness: 0.16, metalness: 0.08 });
  const jadeMat = new THREE.MeshStandardMaterial({ color: 0xd4e0d6, roughness: 0.22, metalness: 0.02 });
  const s1 = new THREE.Mesh(stoneGeo, obsidianMat);
  s1.position.set(-0.08, 0.02, -0.04);
  const s2 = new THREE.Mesh(stoneGeo, jadeMat);
  s2.position.set(0.11, 0.08, 0.05);
  s1.castShadow = s2.castShadow = true;
  gomoku.add(s1, s2);
  root.add(gomoku);

  // 2. Piece_Xiangqi — Rosewood & ebony medallions
  const xiangqi = new THREE.Group();
  xiangqi.name = 'Piece_Xiangqi';
  xiangqi.position.set(-0.34, 0.28, -0.44);
  const discGeo = new THREE.CylinderGeometry(0.24, 0.25, 0.09, 28);
  const redWoodMat = new THREE.MeshStandardMaterial({ color: 0x6f3822, roughness: 0.35 });
  const ebonyMat = new THREE.MeshStandardMaterial({ color: 0x26211d, roughness: 0.3 });
  const d1 = new THREE.Mesh(discGeo, redWoodMat);
  d1.rotation.set(0.5, 0, -0.2);
  const d2 = new THREE.Mesh(discGeo, ebonyMat);
  d2.position.set(0.2, -0.03, -0.12);
  d1.castShadow = d2.castShadow = true;
  xiangqi.add(d1, d2);
  root.add(xiangqi);

  // 3. Piece_Chess — Miniature 2x2 plinth with Ivory King & Ebony Knight
  const chess = new THREE.Group();
  chess.name = 'Piece_Chess';
  chess.position.set(0.28, 0.17, 0.50);
  const ivoryMat = new THREE.MeshStandardMaterial({ color: 0xefe5cc, roughness: 0.24, metalness: 0.02 });
  const chessBrassMat = new THREE.MeshStandardMaterial({ color: 0xc59a4c, roughness: 0.28, metalness: 0.86 });
  const plinthMesh = new THREE.Mesh(new THREE.BoxGeometry(0.42, 0.032, 0.34), redWoodMat);
  plinthMesh.position.y = 0.016;
  const kingBody = new THREE.Mesh(new THREE.CylinderGeometry(0.055, 0.105, 0.34, 20), ivoryMat);
  kingBody.position.set(-0.10, 0.20, 0.02);
  const kingCrossV = new THREE.Mesh(new THREE.BoxGeometry(0.02, 0.08, 0.02), chessBrassMat);
  kingCrossV.position.set(-0.10, 0.41, 0.02);
  const kingCrossH = new THREE.Mesh(new THREE.BoxGeometry(0.065, 0.02, 0.02), chessBrassMat);
  kingCrossH.position.set(-0.10, 0.42, 0.02);
  const knightBase = new THREE.Mesh(new THREE.CylinderGeometry(0.06, 0.098, 0.10, 20), ebonyMat);
  knightBase.position.set(0.10, 0.08, -0.03);
  const knightHead = new THREE.Mesh(new THREE.BoxGeometry(0.14, 0.20, 0.07), obsidianMat);
  knightHead.position.set(0.09, 0.22, -0.03);
  knightHead.rotation.z = 0.18;
  for (const m of [plinthMesh, kingBody, kingCrossV, kingCrossH, knightBase, knightHead]) {
    m.castShadow = true;
    chess.add(m);
  }
  root.add(chess);

  // 4. Piece_Doudizhu — Arched playing card fan
  const doudizhu = new THREE.Group();
  doudizhu.name = 'Piece_Doudizhu';
  doudizhu.position.set(1.10, 0.32, 0.34);
  const cardGeo = new THREE.BoxGeometry(0.24, 0.35, 0.008);
  const cardMat = new THREE.MeshStandardMaterial({ color: 0xfaf5eb, roughness: 0.44 });
  for (let i = 0; i < 5; i++) {
    const card = new THREE.Mesh(cardGeo, cardMat);
    const ang = (i - 2) * 0.22;
    card.position.set(Math.sin(ang) * 0.22, Math.cos(ang) * 0.08, (i - 2) * 0.015);
    card.rotation.set(-0.32, 0.12, -ang);
    card.castShadow = true;
    doudizhu.add(card);
  }
  root.add(doudizhu);

  // 4. Piece_Junqi — Vermilion soapstone scholar seal
  const junqi = new THREE.Group();
  junqi.name = 'Piece_Junqi';
  junqi.position.set(0.96, 0.26, -0.44);
  const sealMat = new THREE.MeshStandardMaterial({ color: 0xb5342a, roughness: 0.26, metalness: 0.04 });
  const sealBody = new THREE.Mesh(new THREE.BoxGeometry(0.24, 0.38, 0.24), sealMat);
  sealBody.position.y = 0.19;
  const finial = new THREE.Mesh(new THREE.TorusGeometry(0.075, 0.022, 10, 20, Math.PI), sealMat);
  finial.position.y = 0.39;
  sealBody.castShadow = finial.castShadow = true;
  junqi.add(sealBody, finial);
  root.add(junqi);

  return root;
}
